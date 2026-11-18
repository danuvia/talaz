//! The program that runs the game. On a Mac, Talaz downloads the mcpelauncher
//! build once and keeps it as its own app, so the game shows up as Talaz. On Linux
//! mcpelauncher ships only on Flathub now, so Talaz installs it from there for the
//! user and runs its programs inside it.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};

use tauri::{AppHandle, Emitter};

const DMG_URL: &str = "https://github.com/minecraft-linux/macos-builder/releases/download/v1.8.5/Minecraft.Bedrock.Launcher.dmg";
const DMG_SHA256: &str = "1faa08ed77f998a4c049b597300525761c5543209de5e51199ab32aa611197f4";
const DMG_APP: &str = "Minecraft Bedrock Launcher.app";

static INSTALLING: Mutex<()> = Mutex::new(());

/// Tells the page what a long step is doing; part is 0 to 1, or nothing when it can't be measured
pub fn progress(app: &AppHandle, text: &str, part: Option<f64>) {
    let _ = app.emit("progress", (text, part));
}

fn bundle() -> Option<PathBuf> {
    Some(crate::root()?.join("runtime/Talaz.app"))
}

const FLATPAK_APP: &str = "io.mrarm.mcpelauncher";

/// One of the runtime's programs, like mcpelauncher-client, ready for its arguments.
/// On Linux it runs inside the Flatpak, which sees only the folders listed in reach
/// The copy of the runtime named for the version being started, once brand made it
static LAUNCH: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

pub fn command(name: &str, reach: &[&Path]) -> Option<Command> {
    if cfg!(target_os = "macos") {
        let launch = LAUNCH.lock().ok().and_then(|l| l.clone()).filter(|b| b.exists());
        let path = launch.or_else(bundle)?.join("Contents/MacOS").join(name);
        return path.exists().then(|| Command::new(path));
    }
    let mut cmd = flatpak();
    cmd.arg("run");
    for dir in reach {
        cmd.arg(format!("--filesystem={}", dir.display()));
    }
    cmd.arg(format!("--command={name}")).arg(FLATPAK_APP);
    Some(cmd)
}

/// A program of the system's. The AppImage points the loader at its own libraries, which
/// the system's programs then load and fail on, so those settings are taken off for them
pub fn system(program: &str) -> Command {
    let mut cmd = Command::new(program);
    for var in ["LD_LIBRARY_PATH", "LD_PRELOAD", "GIO_MODULE_DIR", "GIO_EXTRA_MODULES", "GSETTINGS_SCHEMA_DIR", "GDK_PIXBUF_MODULE_FILE",
                "GDK_PIXBUF_MODULEDIR", "GTK_PATH", "GTK_EXE_PREFIX", "GTK_DATA_PREFIX", "PYTHONHOME", "PYTHONPATH"] {
        cmd.env_remove(var);
    }
    cmd
}

fn flatpak() -> Command {
    system("flatpak")
}

fn flatpak_ok(args: &[&str]) -> bool {
    flatpak().args(args).output().is_ok_and(|out| out.status.success())
}

fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let out = Command::new(program).args(args).output().map_err(|err| format!("{program}: {err}"))?;
    if !out.status.success() {
        return Err(format!("{program} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Saves a download to a file, reporting how far it is
pub fn download(app: &AppHandle, text: &str, mut from: impl Read, to: &Path, done: &mut u64, total: u64) -> Result<(), String> {
    let mut file = std::fs::File::create(to).map_err(|err| err.to_string())?;
    let mut buf = vec![0; 1 << 16];
    let mut shown = u64::MAX;
    loop {
        let n = from.read(&mut buf).map_err(|err| format!("The download stopped: {err}"))?;
        if n == 0 {
            return Ok(());
        }
        file.write_all(&buf[..n]).map_err(|err| err.to_string())?;
        *done += n as u64;
        // one message per megabyte is plenty for a progress bar
        if *done >> 20 != shown {
            shown = *done >> 20;
            progress(app, text, (total > 0).then(|| (*done as f64 / total as f64).min(1.0)));
        }
    }
}

/// The game's own grass block from the version's vanilla pack, shaped like a Mac icon
const ICON_JS: &str = r#"ObjC.import("Cocoa");
function run(argv) {
  var img = $.NSImage.alloc.initWithContentsOfFile(argv[0]), size = 1024;
  var rep = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(null, size, size, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
  $.NSGraphicsContext.saveGraphicsState;
  var ctx = $.NSGraphicsContext.graphicsContextWithBitmapImageRep(rep);
  ctx.imageInterpolation = 1;
  $.NSGraphicsContext.setCurrentContext(ctx);
  $.NSBezierPath.bezierPathWithRoundedRectXRadiusYRadius($.NSMakeRect(100, 100, 824, 824), 185, 185).addClip;
  img.drawInRectFromRectOperationFraction($.NSMakeRect(100, 100, 824, 824), $.NSZeroRect, 2, 1);
  $.NSGraphicsContext.restoreGraphicsState;
  rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $()).writeToFileAtomically(argv[1], true);
}"#;

/// Before each start on a Mac: the Dock and menu bar say Minecraft and its version, with the
/// game's own icon taken from the player's installed copy. Nothing is worth failing a start over
pub fn brand(game: &Path, version: &str) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let Some(base) = bundle() else { return };
    // the Dock names an app after its folder, so each version starts from its own copy,
    // "Minecraft 1.21.114.1.app": an APFS clone, which takes no space, made again when the runtime changes
    let Some(bundle) = base.parent().map(|dir| dir.join(format!("Minecraft {version}.app"))) else { return };
    let exe = |b: &Path| std::fs::metadata(b.join("Contents/MacOS/mcpelauncher-client")).and_then(|m| m.modified()).ok();
    if exe(&bundle).is_none() || exe(&bundle) < exe(&base) {
        let _ = std::fs::remove_dir_all(&bundle);
        if run("/bin/cp", &["-cR".as_ref(), base.as_os_str(), bundle.as_os_str()]).is_err() {
            return;
        }
    }
    *LAUNCH.lock().unwrap() = Some(bundle.clone());
    let plist = bundle.join("Contents/Info.plist");
    let name = format!("Minecraft {version}");
    for key in ["CFBundleName", "CFBundleGetInfoString"] {
        let _ = run("/usr/bin/plutil", &["-replace".as_ref(), key.as_ref(), "-string".as_ref(), name.as_ref(), plist.as_os_str()]);
    }
    let Some(dir) = base.parent() else { return };
    let pack = game.join("assets/assets/resource_packs/vanilla/pack_icon.png");
    let icns = dir.join(format!("icon-{version}.icns"));
    if !icns.exists() && pack.exists() {
        let (js, png, set) = (dir.join("icon.js"), dir.join("icon.png"), dir.join("game.iconset"));
        let _ = std::fs::write(&js, ICON_JS);
        let _ = run("/usr/bin/osascript", &["-l".as_ref(), "JavaScript".as_ref(), js.as_os_str(), pack.as_os_str(), png.as_os_str()]);
        let _ = std::fs::create_dir_all(&set);
        for size in [16, 32, 128, 256, 512] {
            for (scale, file) in [(1, format!("icon_{size}x{size}.png")), (2, format!("icon_{size}x{size}@2x.png"))] {
                let px = (size * scale).to_string();
                let _ = run("/usr/bin/sips", &["-z".as_ref(), px.as_ref(), px.as_ref(), png.as_os_str(), "--out".as_ref(), set.join(file).as_os_str()]);
            }
        }
        let _ = run("/usr/bin/iconutil", &["-c".as_ref(), "icns".as_ref(), set.as_os_str(), "-o".as_ref(), icns.as_os_str()]);
        let _ = std::fs::remove_dir_all(&set);
        let _ = std::fs::remove_file(&png);
        let _ = std::fs::remove_file(&js);
    }
    if icns.exists() {
        let _ = std::fs::copy(&icns, bundle.join("Contents/Resources/minecraft.icns"));
    }
    // the Dock takes the name and icon from Launch Services' record of the app, not the files,
    // so the app is registered again with what changed
    let _ = run("/usr/bin/touch", &[bundle.as_os_str()]);
    let _ = run("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister", &["-f".as_ref(), bundle.as_os_str()]);
}

/// Makes sure the runtime is there, downloading it on first use
pub fn ensure(app: &AppHandle) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        let _guard = INSTALLING.lock().map_err(|err| err.to_string())?;
        if !flatpak_ok(&["--version"]) {
            return Err("Talaz needs Flatpak on Linux. Install it with your distribution's package manager, then press Play again".into());
        }
        if flatpak_ok(&["info", FLATPAK_APP]) {
            return Ok(());
        }
        progress(app, "Installing the game runtime", None);
        let _ = flatpak().args(["remote-add", "--user", "--if-not-exists", "flathub", "https://dl.flathub.org/repo/flathub.flatpakrepo"]).output();
        let out = flatpak().args(["install", "--user", "-y", "--noninteractive", "flathub", FLATPAK_APP]).output().map_err(|err| err.to_string())?;
        if !out.status.success() {
            return Err(format!("Couldn't install the game runtime: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        return Ok(());
    }
    let _guard = INSTALLING.lock().map_err(|err| err.to_string())?;
    let bundle = bundle().ok_or("No home folder")?;
    if bundle.exists() {
        return Ok(());
    }
    let dir = bundle.parent().ok_or("No runtime folder")?;
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let (dmg, mount, part) = (dir.join("runtime.dmg"), dir.join("mount"), dir.join("Talaz.app.part"));

    let res = ureq::get(DMG_URL).call().map_err(|err| format!("Could not download the game runtime: {err}"))?;
    let total = res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    download(app, "Downloading the game runtime", res.into_body().into_reader(), &dmg, &mut 0, total)?;

    progress(app, "Installing the game runtime", None);
    let sum = run("/usr/bin/shasum", &["-a".as_ref(), "256".as_ref(), dmg.as_os_str()])?;
    if sum.split_whitespace().next() != Some(DMG_SHA256) {
        let _ = std::fs::remove_file(&dmg);
        return Err("The downloaded runtime is not the expected file".into());
    }
    let _ = std::fs::remove_dir_all(&part);
    run("/usr/bin/hdiutil", &["attach".as_ref(), "-nobrowse".as_ref(), "-readonly".as_ref(), "-noautoopen".as_ref(), "-mountpoint".as_ref(), mount.as_os_str(), dmg.as_os_str()])?;
    let copied = run("/usr/bin/ditto", &[mount.join(DMG_APP).as_os_str(), part.as_os_str()]);
    let _ = run("/usr/bin/hdiutil", &["detach".as_ref(), "-force".as_ref(), mount.as_os_str()]);
    copied?;
    let _ = std::fs::remove_file(&dmg);

    // the bundle's name is what macOS shows in the menu bar and the Dock
    let plist = part.join("Contents/Info.plist");
    for (key, value) in [
        ("CFBundleName", "Talaz"),
        ("CFBundleGetInfoString", "Talaz"),
        ("CFBundleIdentifier", "dev.danuvia.talaz.game"),
        ("CFBundleExecutable", "mcpelauncher-client"),
    ] {
        run("/usr/bin/plutil", &["-replace".as_ref(), key.as_ref(), "-string".as_ref(), value.as_ref(), plist.as_os_str()])?;
    }
    let png = dir.join("icon.png");
    std::fs::write(&png, include_bytes!("../icons/game.png")).map_err(|err| err.to_string())?;
    // sips can't write icns, so build an iconset for iconutil. A missing icon is not worth failing the install over
    let set = dir.join("game.iconset");
    let _ = std::fs::create_dir_all(&set);
    for size in [16, 32, 128, 256, 512] {
        for (scale, name) in [(1, format!("icon_{size}x{size}.png")), (2, format!("icon_{size}x{size}@2x.png"))] {
            let px = (size * scale).to_string();
            let _ = run("/usr/bin/sips", &["-z".as_ref(), px.as_ref(), px.as_ref(), png.as_os_str(), "--out".as_ref(), set.join(name).as_os_str()]);
        }
    }
    let _ = run("/usr/bin/iconutil", &["-c".as_ref(), "icns".as_ref(), set.as_os_str(), "-o".as_ref(), part.join("Contents/Resources/minecraft.icns").as_os_str()]);
    let _ = std::fs::remove_dir_all(&set);
    let _ = std::fs::remove_file(&png);

    std::fs::rename(&part, &bundle).map_err(|err| err.to_string())
}
