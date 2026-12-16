use std::{env, fs, path::PathBuf};

fn main() -> std::io::Result<()> {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));
    for kind in ["sprites", "costumes", "backdrops", "sounds"] {
        let source = format!("src/modals/data/{kind}.json");
        println!("cargo:rerun-if-changed={source}");
        let mut bytes = fs::read(source)?;
        // Keep the original string escapes, key order, and numeric spellings.
        // JSON whitespace is insignificant only outside quoted strings.
        let mut quoted = false;
        let mut escaped = false;
        bytes.retain(|&byte| {
            if escaped {
                escaped = false;
            } else if quoted && byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = !quoted;
            } else if !quoted && matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                return false;
            }
            true
        });
        fs::write(out.join(format!("{kind}.json")), bytes)?;
    }
    Ok(())
}
