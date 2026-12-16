use std::{env, fs, path::Path};

fn main() {
    // Browsers consume the original WOFF2. Egui needs the uncompressed sfnt tables.
    println!("cargo:rerun-if-changed=assets/fonts");
    let output = env::var_os("OUT_DIR").expect("Cargo supplies OUT_DIR");
    for entry in fs::read_dir("assets/fonts").expect("costume font directory") {
        let path = entry.expect("costume font entry").path();
        if path
            .extension()
            .is_none_or(|extension| extension != "woff2")
        {
            continue;
        }

        let compressed = fs::read(&path).expect("costume font");
        let font = woff2_patched::convert_woff2_to_ttf(&mut compressed.as_slice())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut destination = Path::new(&output).join(path.file_name().expect("font filename"));
        destination.set_extension("sfnt");
        fs::write(destination, font).expect("write decoded font");
    }
}
