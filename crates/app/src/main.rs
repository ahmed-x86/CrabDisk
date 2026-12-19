mod theme;

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

use model::{AtaAttribute, Disk, ScannedDisk};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use ui::{AttributeRow, DiskRow, HealthStatus, InfoRow, MainWindow, Strings};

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
    placeholder_key: &'static str,
}

impl State {
    fn new() -> Self {
        Self {
            disks: Vec::new(),
            selected: None,
            busy: false,
            placeholder_key: "placeholder_select",
        }
    }
}

type SharedState = Arc<Mutex<State>>;

fn lock(state: &SharedState) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn language_file() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("crabdisk").join("language.txt"))
}

fn load_saved_language() -> Option<String> {
    let content = fs::read_to_string(language_file()?).ok()?;
    let code = content.trim();
    if i18n::available().contains(&code) {
        Some(code.to_string())
    } else {
        None
    }
}

fn save_language(code: &str) {
    let Some(path) = language_file() else {
        return;
    };
    if let Some(parent) = path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("crabdisk: could not create config directory: {err}");
            return;
        }
    }
    if let Err(err) = fs::write(&path, format!("{code}\n")) {
        eprintln!("crabdisk: could not save language: {err}");
    }
}

fn update_language_controls(ui: &MainWindow) {
    let languages = i18n::languages();
    let current = i18n::language();
    let names: Vec<SharedString> = languages
        .iter()
        .map(|(_, name)| SharedString::from(name.as_str()))
        .collect();
    let selected = languages
        .iter()
        .position(|(code, _)| *code == current)
        .unwrap_or(0) as i32;
    ui.set_language_names(ModelRc::new(VecModel::from(names)));
    ui.set_selected_language(selected);
}

fn main() -> Result<(), slint::PlatformError> {
    let language = load_saved_language().unwrap_or_else(i18n::detect_from_env);
    i18n::init(&language);
    let ui = MainWindow::new()?;
    apply_strings(&ui);
    update_language_controls(&ui);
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
            update_language_controls(&ui);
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
    let language_state = Arc::clone(&state);
    ui.on_select_language(move |index| {
        if index < 0 {
            return;
        }
        let languages = i18n::languages();
        let Some((code, _)) = languages.get(index as usize) else {
            return;
        };
        let code = *code;
        i18n::set_language(code);
        save_language(code);
        let Some(ui) = weak.upgrade() else {
            return;
        };
        apply_strings(&ui);
        update_language_controls(&ui);
        redraw_texts(&ui, &language_state);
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
            Err(field) => {
                let label = i18n::t(field.label_key());
                let message = i18n::t_args("error_invalid_color", &[("label", &label)]);
                ui.set_custom_error(message.into());
                ui.set_show_custom_error(true);
            }
        }
    });

    start_refresh(ui.as_weak(), Arc::clone(&state));
    ui.run()
}

fn redraw_texts(ui: &MainWindow, state: &SharedState) {
    let disk = {
        let st = lock(state);
        st.selected
            .and_then(|index| st.disks.get(index))
            .and_then(|slot| slot.disk.clone())
    };
    if let Some(disk) = disk {
        show_disk(ui, &disk);
    } else if ui.get_show_placeholder() {
        let key = lock(state).placeholder_key;
        show_placeholder(ui, &i18n::t(key));
    }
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
        set_placeholder(ui.as_weak(), &state, "placeholder_scanning");
    }

    let weak_scan = weak;
    let state_scan = Arc::clone(&state);
    std::thread::spawn(move || {
        let result = smartctl::scan();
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
                st.placeholder_key = "placeholder_no_disks";
            }
            show_list(ui, &lock(state));
            show_message(ui, &i18n::t("message_no_disks"));
            show_placeholder(ui, &i18n::t("placeholder_no_disks"));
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
                st.placeholder_key = "placeholder_reading";
                index
            };
            show_list(ui, &lock(state));
            clear_message(ui);
            show_placeholder(ui, &i18n::t("placeholder_reading"));
            spawn_read(ui.as_weak(), Arc::clone(state), target);
        }
        Err(err) => {
            {
                let mut st = lock(state);
                st.busy = false;
                st.selected = None;
                st.placeholder_key = "placeholder_could_not_scan";
            }
            show_list(ui, &lock(state));
            show_message(ui, &error_text(&err));
            show_placeholder(ui, &i18n::t("placeholder_could_not_scan"));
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
            {
                let mut st = lock(&state);
                st.placeholder_key = "placeholder_reading";
            }
            show_list(&ui, &lock(&state));
            clear_message(&ui);
            show_placeholder(&ui, &i18n::t("placeholder_reading"));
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
                st.placeholder_key = "placeholder_select";
            }
            show_list(ui, &lock(state));
            show_message(ui, &error_text(&err));
            show_placeholder(ui, &i18n::t("placeholder_select"));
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

fn set_placeholder(weak: Weak<MainWindow>, state: &SharedState, key: &'static str) {
    {
        let mut st = lock(state);
        st.placeholder_key = key;
    }
    if let Some(ui) = weak.upgrade() {
        show_placeholder(&ui, &i18n::t(key));
    }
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
    ui.set_reason(reason_text(&assessment.reason).into());
    ui.set_temperature(format_temperature(disk.temperature_c).into());

    let unknown = || i18n::t("value_unknown");
    let mut info = vec![
        info_row(
            &i18n::t("info_model"),
            disk.model.clone().unwrap_or_else(unknown),
        ),
        info_row(
            &i18n::t("info_serial"),
            disk.serial.clone().unwrap_or_else(unknown),
        ),
        info_row(
            &i18n::t("info_firmware"),
            disk.firmware.clone().unwrap_or_else(unknown),
        ),
        info_row(
            &i18n::t("info_capacity"),
            format_capacity(disk.capacity_bytes),
        ),
        info_row(
            &i18n::t("info_protocol"),
            disk.protocol.clone().unwrap_or_else(unknown),
        ),
        info_row(&i18n::t("info_drive_type"), format_drive_type(disk)),
        info_row(
            &i18n::t("info_power_on_hours"),
            format_optional_u64(disk.power_on_hours),
        ),
        info_row(
            &i18n::t("info_power_cycles"),
            format_optional_u64(disk.power_cycles),
        ),
    ];
    let right = info.split_off(4);
    ui.set_info_left(ModelRc::new(VecModel::from(info)));
    ui.set_info_right(ModelRc::new(VecModel::from(right)));

    if let Some(nvme) = &disk.nvme {
        ui.set_nvme(true);
        ui.set_table_title(i18n::t("table_nvme_title").into());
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
        ui.set_table_empty_text(i18n::t("table_no_nvme").into());
        ui.set_attributes(ModelRc::new(VecModel::from(rows)));
    } else {
        ui.set_nvme(false);
        ui.set_table_title(i18n::t("table_ata_title").into());
        let rows: Vec<AttributeRow> = disk
            .ata_attributes
            .iter()
            .enumerate()
            .map(|(index, attr)| attribute_row(attr, index % 2 == 1))
            .collect();
        ui.set_show_table_empty(rows.is_empty());
        ui.set_table_empty_text(i18n::t("table_no_ata").into());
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
    let status = i18n::t(status);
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
        ("row_failed", true, false)
    } else if matches!(attr.id, 5 | 196 | 197 | 198) && attr.raw.is_some_and(|raw| raw > 0) {
        ("row_warning", false, true)
    } else {
        ("row_ok", false, false)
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
        Some(bytes) => format!("{bytes} {}", i18n::t("unit_bytes")),
    }
}

fn format_drive_type(disk: &Disk) -> String {
    match disk.rotation_rate {
        Some(0) => i18n::t("drive_ssd"),
        Some(rpm) => format!("{rpm} RPM"),
        None if disk.nvme.is_some() || disk.protocol.as_deref() == Some("NVMe") => {
            i18n::t("drive_ssd")
        }
        None => i18n::t("drive_unknown"),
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

fn status_text(status: health::Status) -> String {
    let key = match status {
        health::Status::Good => "status_good",
        health::Status::Caution => "status_caution",
        health::Status::Bad => "status_bad",
        health::Status::Unknown => "status_unknown",
    };
    i18n::t(key)
}

fn apply_strings(ui: &MainWindow) {
    let strings = ui.global::<Strings>();
    strings.set_refresh(i18n::t("refresh").into());
    strings.set_reading_status(i18n::t("reading_status").into());
    strings.set_disk_information(i18n::t("disk_information").into());
    strings.set_temperature(i18n::t("temperature").into());
    strings.set_col_name(i18n::t("col_name").into());
    strings.set_col_value(i18n::t("col_value").into());
    strings.set_col_id(i18n::t("col_id").into());
    strings.set_col_attribute(i18n::t("col_attribute").into());
    strings.set_col_worst(i18n::t("col_worst").into());
    strings.set_col_thresh(i18n::t("col_thresh").into());
    strings.set_col_raw(i18n::t("col_raw").into());
    strings.set_col_status(i18n::t("col_status").into());
    strings.set_settings_title(i18n::t("settings_title").into());
    strings.set_back(i18n::t("back").into());
    strings.set_custom_theme(i18n::t("custom_theme").into());
    strings.set_active(i18n::t("active").into());
    strings.set_label_background(i18n::t("label_background").into());
    strings.set_label_surface(i18n::t("label_surface").into());
    strings.set_label_text(i18n::t("label_text").into());
    strings.set_label_accent(i18n::t("label_accent").into());
    strings.set_hex_hint(i18n::t("hex_hint").into());
    strings.set_apply_custom(i18n::t("apply_custom").into());
    strings.set_themes(i18n::t("themes").into());
    strings.set_themes_hint(i18n::t("themes_hint").into());
    strings.set_language(i18n::t("language").into());
    strings.set_language_hint(i18n::t("language_hint").into());
}

fn reason_text(reason: &health::Reason) -> String {
    use health::Reason;
    match reason {
        Reason::NoSmartStatus => i18n::t("reason_no_smart_status"),
        Reason::SmartFailed => i18n::t("reason_smart_failed"),
        Reason::NvmeCriticalWarning(warning) => i18n::t_args(
            "reason_nvme_critical_warning",
            &[("warning", &warning.to_string())],
        ),
        Reason::AttrAtThreshold {
            name,
            id,
            value,
            threshold,
        } => i18n::t_args(
            "reason_attr_threshold",
            &[
                ("name", name),
                ("id", &id.to_string()),
                ("value", &value.to_string()),
                ("threshold", &threshold.to_string()),
            ],
        ),
        Reason::AttrWhenFailed {
            name,
            id,
            when_failed,
        } => i18n::t_args(
            "reason_attr_when_failed",
            &[
                ("name", name),
                ("id", &id.to_string()),
                ("when_failed", when_failed),
            ],
        ),
        Reason::AttrRaw { name, id, raw } => i18n::t_args(
            "reason_attr_raw",
            &[
                ("name", name),
                ("id", &id.to_string()),
                ("raw", &raw.to_string()),
            ],
        ),
        Reason::NvmeMediaErrors(errors) => i18n::t_args(
            "reason_nvme_media_errors",
            &[("errors", &errors.to_string())],
        ),
        Reason::NvmePercentageUsed(used) => i18n::t_args(
            "reason_nvme_percentage_used",
            &[("used", &used.to_string())],
        ),
        Reason::AllPassed => i18n::t("reason_good"),
    }
}

fn error_text(err: &smartctl::SmartctlError) -> String {
    use smartctl::SmartctlError;
    match err {
        SmartctlError::NotInstalled => i18n::t("error_not_installed"),
        SmartctlError::PkexecMissing => i18n::t("error_auth_tool_missing"),
        SmartctlError::AuthorizationCancelled => i18n::t("error_auth_cancelled"),
        SmartctlError::PermissionDenied => i18n::t("error_permission_denied"),
        SmartctlError::Unsupported => i18n::t("error_unsupported"),
        SmartctlError::ScanFailed(detail) => {
            i18n::t_args("error_scan_failed", &[("detail", detail)])
        }
        SmartctlError::ReadFailed(detail) => {
            i18n::t_args("error_read_failed", &[("detail", detail)])
        }
        SmartctlError::InvalidOutput(detail) => {
            i18n::t_args("error_invalid_output", &[("detail", detail)])
        }
    }
}
