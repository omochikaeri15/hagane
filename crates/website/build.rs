use std::fs;
use std::io;
use std::path::Path;

const SHARED: &str = "../foundry/assets/fonts";
const LOCAL: &str = "assets/fonts";

fn main() {
    println!("cargo::rerun-if-changed={SHARED}");

    if let Err(err) = mirror(Path::new(SHARED), Path::new(LOCAL)) {
        panic!("the shared fonts could not be copied into the site's assets: {err}");
    }
}

fn mirror(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;

    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let fresh = fs::read(entry.path())?;

        if fs::read(&target).is_ok_and(|held| held == fresh) {
            continue;
        }

        fs::write(&target, fresh)?;
    }

    Ok(())
}
