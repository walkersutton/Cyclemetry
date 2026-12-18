#[allow(dead_code, unused_imports)]
#[path = "../render/mod.rs"]
mod render;

use std::path::PathBuf;

const USAGE: &str = "\
Usage:
  cargo run --manifest-path src-tauri/Cargo.toml --bin cyclemetry-render-overlay -- \\
    --activity ride.fit --template templates/safa/safa.json --out overlay.mov --width 3840 --height 2160

Required:
  --activity <path>    GPX, FIT, or TCX activity file
  --template <path>    Cyclemetry template JSON
  --out <path>         Output transparent overlay .mov

Options:
  --width <px>         Target overlay width. Use your video width.
  --height <px>        Target overlay height. Use your video height.
  --start <seconds>    Override template scene start.
  --duration <seconds> Override template scene end so the overlay spans this duration.
  --fonts-dir <path>   Font directory. Default: resources/fonts
  --assets-dir <path>  Asset search directory. Repeatable.
                      Default: templates/assets and resources/brand
  -h, --help           Show this help
";

#[derive(Debug)]
struct Args {
    activity: PathBuf,
    template: PathBuf,
    out: PathBuf,
    width: Option<u32>,
    height: Option<u32>,
    start: Option<f64>,
    duration: Option<f64>,
    fonts_dir: PathBuf,
    assets_dirs: Vec<PathBuf>,
}

fn fail(message: impl AsRef<str>) -> ! {
    eprintln!("Error: {}\n\n{USAGE}", message.as_ref());
    std::process::exit(2);
}

fn parse_args() -> Args {
    let mut activity = None;
    let mut template = None;
    let mut out = None;
    let mut width = None;
    let mut height = None;
    let mut start = None;
    let mut duration = None;
    let mut fonts_dir = PathBuf::from("resources/fonts");
    let mut assets_dirs = Vec::new();

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut next = || {
            it.next()
                .unwrap_or_else(|| fail(format!("Missing value for {arg}")))
        };
        match arg.as_str() {
            "--activity" => activity = Some(PathBuf::from(next())),
            "--template" => template = Some(PathBuf::from(next())),
            "--out" => out = Some(PathBuf::from(next())),
            "--width" => {
                width = Some(
                    next()
                        .parse::<u32>()
                        .unwrap_or_else(|_| fail("--width must be a positive integer")),
                )
            }
            "--height" => {
                height = Some(
                    next()
                        .parse::<u32>()
                        .unwrap_or_else(|_| fail("--height must be a positive integer")),
                )
            }
            "--start" => {
                let value = next()
                    .parse::<f64>()
                    .unwrap_or_else(|_| fail("--start must be a non-negative number"));
                if value < 0.0 {
                    fail("--start must be a non-negative number");
                }
                start = Some(value);
            }
            "--duration" => {
                let value = next()
                    .parse::<f64>()
                    .unwrap_or_else(|_| fail("--duration must be a positive number"));
                if value <= 0.0 {
                    fail("--duration must be a positive number");
                }
                duration = Some(value);
            }
            "--fonts-dir" => fonts_dir = PathBuf::from(next()),
            "--assets-dir" => assets_dirs.push(PathBuf::from(next())),
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => fail(format!("Unknown argument: {arg}")),
        }
    }

    if assets_dirs.is_empty() {
        assets_dirs.push(PathBuf::from("templates/assets"));
        assets_dirs.push(PathBuf::from("resources/brand"));
    }

    Args {
        activity: activity.unwrap_or_else(|| fail("Provide --activity")),
        template: template.unwrap_or_else(|| fail("Provide --template")),
        out: out.unwrap_or_else(|| fail("Provide --out")),
        width,
        height,
        start,
        duration,
        fonts_dir,
        assets_dirs,
    }
}

fn canonical_string(path: &PathBuf) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| path.clone())
        .to_string_lossy()
        .to_string()
}

fn run() -> Result<(), String> {
    let args = parse_args();

    if !args.activity.is_file() {
        return Err(format!(
            "Activity file not found: {}",
            args.activity.display()
        ));
    }
    if !args.template.is_file() {
        return Err(format!(
            "Template file not found: {}",
            args.template.display()
        ));
    }
    if !args.fonts_dir.is_dir() {
        return Err(format!(
            "Fonts directory not found: {}",
            args.fonts_dir.display()
        ));
    }
    if args.out.exists() {
        return Err(format!("Output already exists: {}", args.out.display()));
    }
    if let Some(parent) = args.out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create output directory: {e}"))?;
        }
    }

    let config_text = std::fs::read_to_string(&args.template)
        .map_err(|e| format!("Failed to read template: {e}"))?;
    let mut config: serde_json::Value =
        serde_json::from_str(&config_text).map_err(|e| format!("Invalid template JSON: {e}"))?;
    if args.start.is_some() || args.duration.is_some() {
        let scene = config
            .get_mut("scene")
            .and_then(serde_json::Value::as_object_mut)
            .ok_or_else(|| "Template JSON is missing a scene object".to_string())?;
        let start = args
            .start
            .or_else(|| scene.get("start").and_then(serde_json::Value::as_f64))
            .unwrap_or(0.0);
        let start_value = serde_json::Number::from_f64(start)
            .ok_or_else(|| "Invalid render start".to_string())?;
        scene.insert("start".to_string(), serde_json::Value::Number(start_value));

        if let Some(duration) = args.duration {
            let end = start + duration;
            let end_value = serde_json::Number::from_f64(end)
                .ok_or_else(|| "Invalid render duration".to_string())?;
            scene.insert("end".to_string(), serde_json::Value::Number(end_value));
        }
    }
    let target = match (args.width, args.height) {
        (Some(w), Some(h)) => Some((w, h)),
        (None, None) => None,
        _ => return Err("--width and --height must be provided together".to_string()),
    };
    let template = render::template::Template::from_value_scaled(config, target)
        .map_err(|e| format!("Template parse error: {e}"))?;

    let fonts_dir = canonical_string(&args.fonts_dir);
    let assets_owned: Vec<String> = args.assets_dirs.iter().map(canonical_string).collect();
    let assets_dirs: Vec<&str> = assets_owned.iter().map(String::as_str).collect();
    let progress = render::scene::RenderProgress::new();

    println!(
        "Rendering overlay: {}x{} @ {}fps",
        template.scene.width, template.scene.height, template.scene.fps
    );
    println!("Activity: {}", args.activity.display());
    println!("Template: {}", args.template.display());
    println!("Output: {}", args.out.display());

    let activity_path = canonical_string(&args.activity);
    let activity = render::activity::Activity::from_file(&activity_path)?;
    println!(
        "Activity attributes: {}",
        activity.valid_attributes.join(", ")
    );
    if activity.valid_attributes.iter().any(|attr| attr == "power") {
        let non_zero = activity.power.iter().filter(|v| **v > 0.0).count();
        let max_power = activity.power.iter().copied().fold(0.0, f64::max);
        println!(
            "Power samples: {} total, {} non-zero, max {:.0} W",
            activity.power.len(),
            non_zero,
            max_power
        );
    }

    render::scene::render_video(
        &activity_path,
        &template,
        &args.out.to_string_lossy(),
        &fonts_dir,
        &assets_dirs,
        render::scene::ExportFormat::ProRes4444,
        None,
        false,
        &progress,
    )
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}
