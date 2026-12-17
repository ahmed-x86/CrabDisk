fn main() {
    if let Err(err) = slint_build::compile("src/ui/main.slint") {
        eprintln!("Slint compile error: {err}");
        std::process::exit(1);
    }
}
