use std::env;
use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=locales");

    let dir = Path::new("locales")
        .canonicalize()
        .expect("locales directory is missing");
    let mut files: Vec<(String, String)> = fs::read_dir(dir)
        .expect("locales directory is missing")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()?.to_str()? != "txt" {
                return None;
            }
            let code = path.file_stem()?.to_str()?.to_string();
            Some((code, path.display().to_string()))
        })
        .collect();
    files.sort();

    let mut out = String::from("pub static LOCALES: &[(&str, &str)] = &[\n");
    for (code, path) in &files {
        println!("cargo:rerun-if-changed={path}");
        out.push_str(&format!("    (\"{code}\", include_str!(\"{path}\")),\n"));
    }
    out.push_str("];\n");

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR is missing");
    fs::write(Path::new(&out_dir).join("locales.rs"), out).expect("could not write locales.rs");
}
