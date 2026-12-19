mod theme;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

use model::{AtaAttribute, Disk, ScannedDisk};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use ui::{AttributeRow, DiskRow, HealthStatus, InfoRow, MainWindow};

const DASH: &str = "—";

struct ThemeState {
    base: theme::BaseTheme,
    preset: Option<usize>,
}

struct DiskSlot {
    device: String,
    model: Option<String>,
    disk: Option<Disk>,
}

struct State {
    disks: Vec<DiskSlot>,
    selected: Option<usize>,
    busy: bool,
}

impl State {
    fn new() -> Self {
        Self {
            disks: Vec::new(),
            selected: None,
            busy: false,
        }
    }
}

type SharedState = Arc<Mutex<State>>;

fn lock(state: &SharedState) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let state: SharedState = Arc::new(Mutex::new(State::new()));

    let saved_theme = theme::load_saved();
    let theme_state = Rc::new(RefCell::new(ThemeState {
        base: saved_theme.base,
        preset: saved_theme.preset,
    }));
    theme::apply(&ui, &theme_state.borrow().base);
    ui.set_show_settings(false);

    let weak = ui.as_weak();
    let refresh_state = Arc::clone(&state);
    ui.on_refresh(move || {
        start_refresh(weak.clone(), Arc::clone(&refresh_state));
    });

    let weak = ui.as_weak();
    let select_state = Arc::clone(&state);
    ui.on_select_disk(move |index| {
        start_select(weak.clone(), Arc::clone(&select_state), index);
    });

    let weak = ui.as_weak();
    let open_theme = Rc::clone(&theme_state);
    ui.on_open_settings(move || {
        if let Some(ui) = weak.upgrade() {
            let st = open_theme.borrow();
            ui.set_theme_rows(ModelRc::new(VecModel::from(theme::theme_rows())));
            update_theme_controls(&ui, &st);
            ui.set_show_settings(true);
        }
    });

    let weak = ui.as_weak();
    ui.on_close_settings(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_show_settings(false);
        }
    });

    let weak = ui.as_weak();
    let preset_theme = Rc::clone(&theme_state);
    ui.on_select_preset(move |index| {
        if index < 0 {
            return;
        }
        let Some(preset) = theme::presets().get(index as usize) else {
            return;
        };
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let base = preset.base;
        {
            let mut st = preset_theme.borrow_mut();
            st.base = base;
            st.preset = Some(index as usize);
        }
        theme::apply(&ui, &base);
        theme::save_preset(preset.name);
        update_theme_controls(&ui, &preset_theme.borrow());
    });

    let weak = ui.as_weak();
    let custom_theme = Rc::clone(&theme_state);
    ui.on_apply_custom(move |bg, surface, text, accent| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        match theme::parse_custom(
            bg.as_str(),
            surface.as_str(),
            text.as_str(),
            accent.as_str(),
        ) {
            Ok(base) => {
                {
                    let mut st = custom_theme.borrow_mut();
                    st.base = base;
                    st.preset = None;
                }
                theme::apply(&ui, &base);
                theme::save_custom(&base);
                update_theme_controls(&ui, &custom_theme.borrow());
            }
            Err(message) => {
                ui.set_custom_error(message.into());
                ui.set_show_custom_error(true);
            }
        }
    });

    start_refresh(ui.as_weak(), Arc::clone(&state));
    ui.run()
}

fn update_theme_controls(ui: &MainWindow, theme_state: &ThemeState) {
    let selected = match theme_state.preset {
        Some(index) => index as i32,
        None => -1,
    };
    ui.set_selected_preset(selected);
    ui.set_custom_bg(theme_state.base.bg.to_hex().into());
    ui.set_custom_surface(theme_state.base.surface.to_hex().into());
    ui.set_custom_text(theme_state.base.text.to_hex().into());
    ui.set_custom_accent(theme_state.base.accent.to_hex().into());
    ui.set_custom_active(theme_state.preset.is_none());
    ui.set_show_custom_error(false);
    ui.set_custom_error(SharedString::default());
}

fn start_refresh(weak: Weak<MainWindow>, state: SharedState) {
    let previous_device = {
        let mut st = lock(&state);
        if st.busy {
            return;
        }
        let previous = st
            .selected
            .and_then(|index| st.disks.get(index))
            .map(|slot| slot.device.clone());
        st.busy = true;
        st.disks.clear();
        st.selected = None;
        previous
    };

    if let Some(ui) = weak.upgrade() {
        show_list(&ui, &lock(&state));
        clear_message(&ui);
        show_placeholder(&ui, "Scanning disks…");
    }

    let weak_scan = weak;
    let state_scan = Arc::clone(&state);
    std::thread::spawn(move || {
        let result = smartctl::scan_elevated();
        let _ = weak_scan.upgrade_in_event_loop(move |ui| {
            finish_scan(&ui, &state_scan, result, previous_device);
        });
    });
}

fn finish_scan(
    ui: &MainWindow,
    state: &SharedState,
    result: Result<Vec<ScannedDisk>, smartctl::SmartctlError>,
    previous_device: Option<String>,
) {
    match result {
        Ok(scanned) if scanned.is_empty() => {
            {
                let mut st = lock(state);
                st.busy = false;
                st.selected = None;
            }
            show_list(ui, &lock(state));
            show_message(ui, "No disks found. smartctl --scan returned no devices.");
            show_placeholder(ui, "No disks found.");
        }
        Ok(scanned) => {
            let target = {
                let mut st = lock(state);
                st.disks = scanned
                    .into_iter()
                    .map(|entry| DiskSlot {
                        device: entry.device,
                        model: None,
                        disk: None,
                    })
                    .collect();
                let index = previous_device
                    .and_then(|device| st.disks.iter().position(|slot| slot.device == device))
                    .unwrap_or(0);
                st.selected = Some(index);
                st.busy = true;
                index
            };
            show_list(ui, &lock(state));
            clear_message(ui);
            show_placeholder(ui, "Reading disk…");
            spawn_read(ui.as_weak(), Arc::clone(state), target);
        }
        Err(err) => {
            {
                let mut st = lock(state);
                st.busy = false;
                st.selected = None;
            }
            show_list(ui, &lock(state));
            show_message(ui, &err.to_string());
            show_placeholder(ui, "Could not scan disks.");
        }
    }
}

fn start_select(weak: Weak<MainWindow>, state: SharedState, index: i32) {
    if index < 0 {
        return;
    }
    let index = index as usize;

    let cached: Option<Disk> = {
        let mut st = lock(&state);
        if st.busy {
            return;
        }
        let Some(slot) = st.disks.get(index) else {
            return;
        };
        let cached = slot.disk.clone();
        if cached.is_none() {
            st.busy = true;
        }
        st.selected = Some(index);
        cached
    };

    let Some(ui) = weak.upgrade() else {
        return;
    };

    match cached {
        Some(disk) => {
            show_list(&ui, &lock(&state));
            clear_message(&ui);
            show_disk(&ui, &disk);
        }
        None => {
            show_list(&ui, &lock(&state));
            clear_message(&ui);
            show_placeholder(&ui, "Reading disk…");
            spawn_read(weak.clone(), Arc::clone(&state), index);
        }
    }
}

fn spawn_read(weak: Weak<MainWindow>, state: SharedState, index: usize) {
    let device = {
        let st = lock(&state);
        match st.disks.get(index) {
            Some(slot) => slot.device.clone(),
            None => return,
        }
    };

    std::thread::spawn(move || {
        let result = smartctl::read_disk(&device);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            finish_read(&ui, &state, index, result);
        });
    });
}

fn finish_read(
    ui: &MainWindow,
    state: &SharedState,
    index: usize,
    result: Result<Disk, smartctl::SmartctlError>,
) {
    match result {
        Ok(disk) => {
            {
                let mut st = lock(state);
                st.busy = false;
                st.selected = Some(index);
                if let Some(slot) = st.disks.get_mut(index) {
                    slot.model = disk.model.clone();
                    slot.disk = Some(disk.clone());
                }
            }
            show_list(ui, &lock(state));
            clear_message(ui);
            show_disk(ui, &disk);
        }
        Err(err) => {
            {
                let mut st = lock(state);
                st.busy = false;
                st.selected = None;
            }
            show_list(ui, &lock(state));
            show_message(ui, &err.to_string());
            show_placeholder(ui, "Select a disk to view its health.");
        }
    }
}

fn show_list(ui: &MainWindow, state: &State) {
    let rows: Vec<DiskRow> = state
        .disks
        .iter()
        .enumerate()
        .map(|(index, slot)| DiskRow {
            device: slot.device.clone().into(),
            model: slot.model.clone().unwrap_or_default().into(),
            selected: state.selected == Some(index),
        })
        .collect();
    ui.set_disks(ModelRc::new(VecModel::from(rows)));
    ui.set_busy(state.busy);
    ui.set_can_refresh(!state.busy);
}

fn show_placeholder(ui: &MainWindow, text: &str) {
    ui.set_has_selection(false);
    ui.set_show_placeholder(true);
    ui.set_placeholder(text.into());
}

fn show_message(ui: &MainWindow, text: &str) {
    ui.set_message(text.into());
    ui.set_show_message(true);
}

fn clear_message(ui: &MainWindow) {
    ui.set_show_message(false);
    ui.set_message(SharedString::default());
}

fn show_disk(ui: &MainWindow, disk: &Disk) {
    let assessment = health::assess(disk);
    ui.set_status(ui_status(assessment.status));
    ui.set_status_text(status_text(assessment.status).into());
    ui.set_reason(assessment.reason.into());
    ui.set_temperature(format_temperature(disk.temperature_c).into());

    let mut info = vec![
        info_row(
            "Model",
            disk.model.clone().unwrap_or_else(|| "Unknown".into()),
        ),
        info_row(
            "Serial Number",
            disk.serial.clone().unwrap_or_else(|| "Unknown".into()),
        ),
        info_row(
            "Firmware",
            disk.firmware.clone().unwrap_or_else(|| "Unknown".into()),
        ),
        info_row("Capacity", format_capacity(disk.capacity_bytes)),
        info_row(
            "Protocol",
            disk.protocol.clone().unwrap_or_else(|| "Unknown".into()),
        ),
        info_row("Drive Type", format_drive_type(disk)),
        info_row("Power-On Hours", format_optional_u64(disk.power_on_hours)),
        info_row("Power Cycles", format_optional_u64(disk.power_cycles)),
    ];
    let right = info.split_off(4);
    ui.set_info_left(ModelRc::new(VecModel::from(info)));
    ui.set_info_right(ModelRc::new(VecModel::from(right)));

    if let Some(nvme) = &disk.nvme {
        ui.set_nvme(true);
        ui.set_table_title("NVMe Health Information".into());
        let rows: Vec<AttributeRow> = nvme
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| AttributeRow {
                id: SharedString::default(),
                name: humanize(&field.name).into(),
                value: field.value.to_string().into(),
                worst: SharedString::default(),
                threshold: SharedString::default(),
                raw: SharedString::default(),
                status: SharedString::default(),
                failed: false,
                warning: false,
                alternate: index % 2 == 1,
            })
            .collect();
        ui.set_show_table_empty(rows.is_empty());
        ui.set_table_empty_text("No NVMe health log reported by this disk.".into());
        ui.set_attributes(ModelRc::new(VecModel::from(rows)));
    } else {
        ui.set_nvme(false);
        ui.set_table_title("SMART Attributes".into());
        let rows: Vec<AttributeRow> = disk
            .ata_attributes
            .iter()
            .enumerate()
            .map(|(index, attr)| attribute_row(attr, index % 2 == 1))
            .collect();
        ui.set_show_table_empty(rows.is_empty());
        ui.set_table_empty_text("No SMART attributes reported by this disk.".into());
        ui.set_attributes(ModelRc::new(VecModel::from(rows)));
    }

    ui.set_show_placeholder(false);
    ui.set_has_selection(true);
}

fn info_row(label: &str, value: String) -> InfoRow {
    InfoRow {
        label: label.into(),
        value: value.into(),
    }
}

fn attribute_row(attr: &AtaAttribute, alternate: bool) -> AttributeRow {
    let (status, failed, warning) = row_status(attr);
    AttributeRow {
        id: attr.id.to_string().into(),
        name: attr.name.clone().into(),
        value: format_optional_i64(attr.value).into(),
        worst: format_optional_i64(attr.worst).into(),
        threshold: format_optional_i64(attr.threshold).into(),
        raw: format_raw(attr).into(),
        status: status.into(),
        failed,
        warning,
        alternate,
    }
}

fn row_status(attr: &AtaAttribute) -> (&'static str, bool, bool) {
    let below_threshold = attr.prefailure
        && matches!(
            (attr.threshold, attr.value),
            (Some(threshold), Some(value)) if threshold > 0 && value <= threshold
        );
    let when_failed = attr
        .when_failed
        .as_deref()
        .is_some_and(|reason| !reason.is_empty());
    if below_threshold || when_failed {
        ("FAILED", true, false)
    } else if matches!(attr.id, 5 | 196 | 197 | 198) && attr.raw.is_some_and(|raw| raw > 0) {
        ("Warning", false, true)
    } else {
        ("OK", false, false)
    }
}

fn format_raw(attr: &AtaAttribute) -> String {
    attr.raw_text
        .as_deref()
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .or_else(|| attr.raw.map(|raw| raw.to_string()))
        .unwrap_or_else(|| DASH.to_string())
}

fn format_optional_i64(value: Option<i64>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| DASH.to_string())
}

fn format_optional_u64(value: Option<u64>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| DASH.to_string())
}

fn format_temperature(celsius: Option<i64>) -> String {
    celsius
        .map(|t| format!("{t} °C"))
        .unwrap_or_else(|| DASH.to_string())
}

fn format_capacity(bytes: Option<u64>) -> String {
    match bytes {
        None => DASH.to_string(),
        Some(bytes) if bytes >= 1_000_000_000_000 => {
            format!("{:.2} TB", bytes as f64 / 1_000_000_000_000.0)
        }
        Some(bytes) if bytes >= 1_000_000_000 => {
            format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
        }
        Some(bytes) if bytes >= 1_000_000 => {
            format!("{:.1} MB", bytes as f64 / 1_000_000.0)
        }
        Some(bytes) => format!("{bytes} bytes"),
    }
}

fn format_drive_type(disk: &Disk) -> String {
    match disk.rotation_rate {
        Some(0) => "SSD".to_string(),
        Some(rpm) => format!("{rpm} RPM"),
        None if disk.nvme.is_some() || disk.protocol.as_deref() == Some("NVMe") => {
            "SSD".to_string()
        }
        None => "Unknown".to_string(),
    }
}

fn humanize(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn ui_status(status: health::Status) -> HealthStatus {
    match status {
        health::Status::Good => HealthStatus::Good,
        health::Status::Caution => HealthStatus::Caution,
        health::Status::Bad => HealthStatus::Bad,
        health::Status::Unknown => HealthStatus::Unknown,
    }
}

fn status_text(status: health::Status) -> &'static str {
    match status {
        health::Status::Good => "Good",
        health::Status::Caution => "Caution",
        health::Status::Bad => "Bad",
        health::Status::Unknown => "Unknown",
    }
}
