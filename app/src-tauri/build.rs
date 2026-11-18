fn main() {
    // CurseForge's key for the Browse page: CURSEFORGE_KEY in CI, ~/.config/talaz/curseforge-key
    // on a developer's computer. Never in the repository
    println!("cargo:rerun-if-env-changed=CURSEFORGE_KEY");
    let file = std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config/talaz/curseforge-key"));
    if let Some(file) = &file {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    let key = std::env::var("CURSEFORGE_KEY").ok().or_else(|| file.and_then(|f| std::fs::read_to_string(f).ok()));
    if let Some(key) = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        println!("cargo:rustc-env=CURSEFORGE_KEY={key}");
    }
    // the Lua mods' header lines, for the Mods page: each file's "--@" lines after a "--@@ file" line
    let scripts = std::path::Path::new("../../mod/scripts");
    println!("cargo:rerun-if-changed={}", scripts.display());
    let mut headers = String::new();
    let mut files: Vec<_> = std::fs::read_dir(scripts).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "lua")).collect();
    files.sort();
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        headers.push_str(&format!("--@@ {}\n", file.display()));
        for line in std::fs::read_to_string(&file).unwrap_or_default().lines().filter(|l| l.starts_with("--@ ")) {
            headers.push_str(line);
            headers.push('\n');
        }
    }
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("scripts.txt"), headers).unwrap();
    // the built-in Lua mods' whole files, which the launcher writes into each instance's mods
    // folder. A bundle's parts go into one file, each part after a "--@@@ file" line
    let mut files: Vec<_> = std::fs::read_dir(scripts).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "lua")).collect();
    files.sort();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut list: Vec<(String, String)> = Vec::new();
    let mut bundles: std::collections::BTreeMap<String, String> = Default::default();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        match text.lines().find_map(|l| l.strip_prefix("--@ part ")) {
            Some(part) => bundles.entry(part.trim().to_string()).or_default().push_str(&format!("--@@@ {name}\n{text}\n")),
            None => list.push((name, text)),
        }
    }
    for (part, text) in bundles {
        list.push((format!("{part}.lua"), text));
    }
    list.sort();
    let mut code = String::from("&[\n");
    for (name, text) in list {
        let path = out.join(format!("builtin-{name}"));
        std::fs::write(&path, text).unwrap();
        code.push_str(&format!("    ({:?}, include_str!({:?})),\n", name, path.display().to_string()));
    }
    code.push(']');
    std::fs::write(out.join("builtins.rs"), code).unwrap();
    tauri_build::build()
}
