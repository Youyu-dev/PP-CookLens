use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let icons_dir = manifest_dir.join("assets").join("icons");
    println!("cargo:rerun-if-changed={}", icons_dir.display());

    let mut icons = BTreeMap::new();
    collect_png_icons(&icons_dir, &mut icons);

    let mut generated = String::from(
        "fn bundled_ingredient_icon_asset(filename: &str) -> Option<String> {\n    match filename {\n",
    );
    for (filename, path) in icons {
        let relative_path = path
            .strip_prefix(&manifest_dir)
            .expect("icon path should be under the project root")
            .to_string_lossy()
            .replace('\\', "/");
        let asset_path = format!("/{relative_path}");
        generated.push_str(&format!(
            "        {filename:?} => Some(asset!({asset_path:?}).to_string()),\n"
        ));
    }
    generated.push_str("        _ => None,\n    }\n}\n");

    let output_path =
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("ingredient_icon_assets.rs");
    fs::write(output_path, generated).expect("failed to write ingredient icon asset map");
}

fn collect_png_icons(directory: &Path, icons: &mut BTreeMap<String, PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", directory.display()))
        .map(|entry| entry.expect("failed to read icon directory entry"))
        .collect();
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_png_icons(&path, icons);
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        {
            if let Some(filename) = path.file_name().and_then(|filename| filename.to_str()) {
                icons.entry(filename.to_owned()).or_insert(path);
            }
        }
    }
}
