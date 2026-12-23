//! Directory File — a dual-pane file manager.
//! Hide the console window when launched from Explorer or a shortcut. The
//! screenshot/help output is still attached if started from a console.
#![cfg_attr(windows, windows_subsystem = "windows")]

//! Usage: DirectoryFile [folder] [--screenshot <file.png>]

mod app;
mod audio_support;
mod audio_tags;
mod columns;
mod clipboard;
mod colorize;
mod commands;
mod compare;
mod drives;
mod elevate;
mod explorer_cleanup;
mod fast_search;
mod fast_search_ui;
mod http;
mod icons;
mod lang;
mod manual;
mod model;
mod ops;
mod open_with;
mod panel;
mod preview;
mod recycle;
mod rename_engine;
mod rename_presets;
mod shell_menu;
mod single_instance;
mod sysicons;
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
    println!("  --theme bright|dark|warm|xp|sage  start with a colour theme");
    println!("                        system = follow Windows, time = follow the clock");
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
                    // Accept the retired names as aliases for the merged light theme.
                    Some("mac") => theme = Some(theme::Theme::MacLight),
                    Some("win11") => theme = Some(theme::Theme::Win11),
                    Some("bright") | Some("cool") | Some("opus") => theme = Some(theme::Theme::Bright),
                    Some("dark") => theme = Some(theme::Theme::Dark),
                    Some("warm") => theme = Some(theme::Theme::Warm),
                    Some("system") => theme = Some(theme::Theme::System),
                    Some("time") => theme = Some(theme::Theme::TimeOfDay), 
                    _ => eprintln!("--theme needs mac, win11, bright, dark, warm, system or time"),
                }
                i += 2;
                continue;
            }
            "--set-default" | "--restore-default" => {
                eprintln!(
                    "{arg} was removed: DirectoryFile no longer changes the Windows shell registry."
                );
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
    // A top-bar mode switch closes the current instance first and leaves this
    // marker. Now that no old instance owns the single-instance port, relaunch
    // into the requested privilege mode; otherwise the new copy would simply
    // forward to the old window and never change privileges.
    if screenshot.is_none() {
        if let Some(mode) = elevate::take_mode_switch_request() {
            if let Ok(exe) = std::env::current_exe() {
                let result = match mode {
                    elevate::PrivilegeMode::Admin => {
                        elevate::shell_execute_runas_visible_now(&exe, "")
                    }
                    elevate::PrivilegeMode::Normal => elevate::launch_normal_visible(&exe),
                };
                match result {
                    Ok(()) => return Ok(()),
                    Err(e) => eprintln!("mode-switch relaunch failed: {e:?}"),
                }
            }
        }
    }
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
