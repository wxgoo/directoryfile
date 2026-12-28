//! Directory File — a dual-pane file manager.
//! Hide the console window when launched from Explorer or a shortcut. The
//! screenshot/help output is still attached if started from a console.
#![cfg_attr(windows, windows_subsystem = "windows")]

//! Usage: DirectoryFile [folder] [--screenshot <file.png>]

mod app;
mod archive_view;
mod audio_support;
mod audio_tags;
mod bookmarks;
mod columns;
mod clipboard;
mod colorize;
mod commands;
mod compare;
mod drives;
mod editor;
mod elevate;
mod explorer_cleanup;
mod fast_search;
mod fast_search_ui;
mod http;
mod icons;
mod ime;
mod keybindings;
mod lang;
mod manual;
mod model;
mod new_file;
mod ops;
mod open_with;
mod oplog;
mod panel;
mod preview;
mod recycle;
mod rename_engine;
mod rename_presets;
mod shell_integration;
mod shell_menu;
mod single_instance;
mod sysicons;
mod system_dirs;
mod theme;
mod toolbar_config;
mod tools;
mod trash;
mod ui;
mod update;

use std::path::PathBuf;

fn print_help() {
    println!("Directory File — a two-pane file manager");
    println!();
    println!("Usage: DirectoryFile [folder] [--screenshot <file.png>]");
    println!();
    println!("  folder                 start in this folder (default: last visited folder, or Downloads)");
    println!("  --screenshot <file>    draw the window, save it as a PNG, then exit");
    println!("  --lang zh|en           start in Chinese (default) or English");
    println!("  --theme candy|sky|starry|sunset|mac|win11|bright|warm|dark|system|time  start with a colour theme");
    println!("                        system = follow Windows, time = follow the clock");
    println!("  --set-default         enable safe per-user shell integration and exit");
    println!("  --restore-default     restore exact pre-integration registry snapshot and exit");
    println!("  -h, --help             show this text");
}

fn main() -> eframe::Result<()> {
    // Hidden helper modes run before anything else (no window, no cleanup,
    // no single-instance check):
    //  --elevated-copy <job> <result>  repeat a refused copy with admin rights
    //  --apply-update  <job> <result>  swap the executable for the new build
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().map(String::as_str) == Some("--elevated-copy") {
            let code = match (args.get(1), args.get(2)) {
                (Some(job), Some(result)) => elevate::run_elevated_child(job, result),
                _ => 2,
            };
            std::process::exit(code);
        }
        if args.first().map(String::as_str) == Some("--apply-update") {
            let code = match (args.get(1), args.get(2)) {
                (Some(job), Some(result)) => update::run_apply_update(job, result),
                (Some(job), None) => update::run_apply_update(job, ""),
                _ => 2,
            };
            std::process::exit(code);
        }
        if args.first().map(String::as_str) == Some("--mode-switch-relaunch") {
            let mode = args.get(1).map(String::as_str).unwrap_or("normal");
            let pid = args.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            std::process::exit(elevate::run_mode_switch_relaunch(mode, pid));
        }
        if args.first().map(String::as_str) == Some("--reveal") {
            if let Some(path) = args.get(1) {
                app::reveal_in_system(std::path::Path::new(path));
                // Keep the process alive until the background worker has
                // restored any temporarily suspended shell override.
                std::thread::sleep(std::time::Duration::from_millis(1800));
            }
            return Ok(());
        }
    }
    // A previous automatic update renamed the old build to `.old`; remove it
    // once the helper that swapped it has exited.
    update::cleanup_leftovers();
    // The retired "set as default file manager" feature left per-user shell
    // overrides behind that make Explorer open a new window for every folder.
    // Remove them before anything else; once gone this does nothing.
    explorer_cleanup::cleanup_legacy();
    let mut screenshot: Option<PathBuf> = None;
    let mut lang: Option<lang::Lang> = None;
    let mut theme: Option<theme::Theme> = None;
    let mut start: Option<PathBuf> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].clone();
        match arg.as_str() {
            "--screenshot" => {
                if let Some(value) = args.get(i + 1) {
                    screenshot = Some(PathBuf::from(value));
                    i += 2;
                    continue;
                } else {
                    eprintln!("--screenshot needs a file name, for example: --screenshot shots/now.png");
                }
            }
            "--lang" => {
                match args.get(i + 1).map(|s| s.as_str()) {
                    Some("zh") => lang = Some(crate::lang::Lang::Zh),
                    Some("en") => lang = Some(crate::lang::Lang::En),
                    _ => eprintln!("--lang needs zh or en"),
                }
                i += 2;
                continue;
            }
            "--theme" => {
                match args.get(i + 1).map(|s| s.as_str()) {
                    Some("candy") | Some("star") => theme = Some(theme::Theme::Candy),
                    Some("sky") | Some("cloud") => theme = Some(theme::Theme::Sky),
                    Some("starry") => theme = Some(theme::Theme::Starry),
                    Some("sunset") | Some("rocket") => theme = Some(theme::Theme::Sunset),
                    Some("mac") => theme = Some(theme::Theme::MacLight),
                    Some("win11") => theme = Some(theme::Theme::Win11),
                    Some("bright") | Some("cool") | Some("opus") => theme = Some(theme::Theme::Bright),
                    Some("dark") => theme = Some(theme::Theme::Dark),
                    Some("warm") => theme = Some(theme::Theme::Warm),
                    Some("system") => theme = Some(theme::Theme::System),
                    Some("time") => theme = Some(theme::Theme::TimeOfDay),
                    _ => eprintln!("--theme needs candy, sky, starry, sunset, mac, win11, bright, dark, warm, system or time"),
                }
                i += 2;
                continue;
            }
            "--set-default" => {
                match shell_integration::apply(&shell_integration::Scope::ALL) {
                    Ok(what) => println!("已启用 Shell 集成：{what}"),
                    Err(e) => eprintln!("设置失败：{e}"),
                }
                return Ok(());
            }
            "--restore-default" => {
                match shell_integration::restore_all() {
                    Ok(n) => println!("已精确还原 {n} 项原始注册表记录"),
                    Err(e) => eprintln!("还原失败：{e}"),
                }
                return Ok(());
            }
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
            other if other.starts_with('-') => {
                eprintln!("unknown option: {other} (try --help)");
            }
            other => {
                start = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    if let Some(t) = theme {
        theme::set_for_session(t);
    }
    // Shell namespace arguments (::{...}, shell:, /select, ...) are never our
    // folders: hand them back to Explorer verbatim so virtual folders work.
    if screenshot.is_none() {
        if let Some(arg) = start.as_ref() {
            let raw = arg.to_string_lossy().to_string();
            if shell_integration::should_delegate_to_explorer(&raw) {
                let _ = shell_integration::open_in_explorer(&raw);
                return Ok(());
            }
        }
    }
    // Clear a leftover marker from older builds; relaunching is now driven by
    // the detached `--mode-switch-relaunch` helper instead of startup.
    let _ = elevate::take_mode_switch_request();
    // Screenshots run several processes concurrently in CI; they must each
    // draw their own window, so they opt out of single-instance detection.
    if screenshot.is_none() {
        match single_instance::acquire(start.as_deref()) {
            single_instance::Startup::Forwarded => return Ok(()),
            single_instance::Startup::Primary(guard) => {
                return app::run(screenshot, start, lang, Some(guard));
            }
            single_instance::Startup::Unavailable => {
                // The port is taken by an unrelated program. Still launch.
            }
        }
    }
    app::run(screenshot, start, lang, None)
}
