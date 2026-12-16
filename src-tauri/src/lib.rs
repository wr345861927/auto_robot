mod adaptation;
mod adaptation_check;
mod adb;
mod archive;
mod assets;
mod commands;
mod core;
mod data_dir;
mod diagnostics;
mod expression;
mod matching;
mod parallel;
mod runtime;
mod schedule;
mod smart_ocr;
mod storage;
mod stream;
mod util;
mod validation;
mod verification;
mod vision;
use data_dir::Workspace;
use serde_json::json;
use std::{path::PathBuf, sync::Arc};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    Manager,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
fn self_check() -> util::Result<serde_json::Value> {
    let resource = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .unwrap()
        .to_path_buf();
    let data = std::env::var_os("AUTO_ROBOT_DATA_DIR")
        .map(PathBuf::from)
        .ok_or("--self-check 需要 AUTO_ROBOT_DATA_DIR 指定独立诊断目录")?;
    let core = core::Core::open(data, resource)?;
    let vision = core
        .vision
        .request(json!({"operation":"hello"}), 1, || false)?;
    let worker_error_reported = core
        .vision
        .request(
            json!({"operation":"diagnostic-invalid-operation"}),
            1,
            || false,
        )
        .is_err();
    let worker_recovered = core
        .vision
        .request(json!({"operation":"hello"}), 1, || false)?["ready"]
        == true;
    let cancelled_request = core
        .vision
        .request(json!({"operation":"hello"}), 1, || true)
        .is_err();
    let expression = expression::eval(
        "exists(missing.number) && missing.number > 0 || 9 % 3 == 0",
        &json!({}),
    )?;
    let marker = util::id();
    core.store
        .put("diagnostic", "reopen", &json!({"marker":marker}))?;
    let reopened = storage::Store::open(&core.data.join(data_dir::DATABASE))?;
    let persisted = reopened.get("diagnostic", "reopen")?["marker"] == marker;
    drop(reopened);
    core.store.delete("diagnostic", "reopen")?;
    let diagnostic_id = util::id();
    let export_task = json!({"schemaVersion":1,"id":diagnostic_id,"name":"诊断任务",
        "category":"general","entryNodeId":"end","variables":{},
        "limits":{"maxSteps":10,"maxDurationSecs":30,"maxConsumables":0},
        "nodes":[{"id":"end","type":"end","params":{}}],"edges":[]});
    core.store.put("task", &diagnostic_id, &export_task)?;
    let zip = core.data.join("diagnostic-roundtrip.zip");
    archive::export(&core, &diagnostic_id, &zip)?;
    let before_assets: std::collections::HashSet<String> = core
        .store
        .list("asset")?
        .iter()
        .map(|a| util::s(a, "id").to_string())
        .collect();
    let imported = archive::import(&core, &zip)?;
    let imported_tasks = util::arr(&imported, "tasks");
    let roundtrip = !imported_tasks.is_empty();
    for task in &imported_tasks {
        core.store.delete("task", util::s(task, "id"))?;
    }
    for asset in core.store.list("asset")? {
        if !before_assets.contains(util::s(&asset, "id")) {
            core.store.delete("asset", util::s(&asset, "id"))?;
            let _ = std::fs::remove_file(util::s(&asset, "path"));
        }
    }
    core.store.delete("task", &diagnostic_id)?;
    let _ = std::fs::remove_file(zip);
    let schedule_check = diagnostics::scheduler_check(&core)?;
    let report = json!({"ok":persisted&&roundtrip&&expression==true&&worker_error_reported&&worker_recovered&&cancelled_request,"dataDir":core.data,"resourceDir":core.resource,"adbExecutable":core.adb().path,"visionLocations":core.vision.locations()?,"tasks":core.store.list("task")?.len(),"assets":core.store.list("asset")?.len(),"vision":vision,"workerErrorReported":worker_error_reported,"workerRecovered":worker_recovered,"cancelledRequestRejected":cancelled_request,"expression":expression,"persistenceReopen":persisted,"zipRoundtrip":roundtrip,"numericSamples":{"percent":util::parse_number("-3.9%"),"plus":util::parse_number("+12.9"),"letter":util::parse_number("O.9"),"grouped":util::parse_number("-4,560 ↓"),"ambiguousComma":util::parse_number("1,56"),"text":util::parse_number("2026"),"numericSanity":{"ok":util::parse_number("-3.9%")==json!(-3.9)&&util::parse_number("+12.9")==json!(12.9)&&util::parse_number("O.9").is_null()&&util::parse_number("-4,560 ↓")==json!(-4560.0)&&util::parse_number("1,56").is_null()&&util::parse_number("2026")==json!(2026.0)}},"adbVersion":core.adb().text(None,&["version"])?});
    let mut report = report;
    report["scheduling"] = schedule_check;
    report["ok"] = json!(
        report["ok"] == true
            && report["numericSamples"]["numericSanity"]["ok"] == true
            && report["scheduling"]["deduplicated"] == true
            && report["scheduling"]["missedSkipped"] == true
    );
    core.shutdown();
    Ok(report)
}
fn stop_tasks(app: &tauri::AppHandle) {
    if let Some(workspace) = app.try_state::<Arc<Workspace>>() {
        if let Ok(core) = workspace.current() {
            core.stop_all();
        }
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args
        .iter()
        .any(|arg| arg == "--parallel-check" || arg == "--adaptation-check")
    {
        let result = (|| -> util::Result<serde_json::Value> {
            let base = std::env::var_os("AUTO_ROBOT_DATA_DIR")
                .map(PathBuf::from)
                .ok_or("并行诊断需要 AUTO_ROBOT_DATA_DIR 指定独立目录")?;
            let data = base.join(format!("parallel-check-{}", util::id()));
            let resource = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources");
            let core = core::Core::open(data, resource)?;
            let report = if args.iter().any(|a| a == "--adaptation-check") {
                adaptation_check::run(&core)
            } else {
                runtime::check_parallel(&core)
            };
            core.shutdown();
            report
        })();
        let report = result.unwrap_or_else(|error| json!({"ok":false,"error":error}));
        if let Some(path) = args
            .iter()
            .position(|a| a == "--report")
            .and_then(|i| args.get(i + 1))
        {
            let _ = util::write_json(&PathBuf::from(path), &report);
        }
        println!("{report}");
        std::process::exit(if report["ok"] == true { 0 } else { 1 });
    }
    if args.iter().any(|arg| arg == "--ipc-check") && !diagnostics::enabled() {
        eprintln!("--ipc-check 需要 AUTO_ROBOT_DATA_DIR 指定独立诊断目录");
        std::process::exit(1);
    }
    if args.iter().any(|a| a == "--self-check") {
        let result = self_check();
        let code = if result.as_ref().is_ok_and(|report| report["ok"] == true) {
            0
        } else {
            1
        };
        let report = result.unwrap_or_else(|error| json!({"ok":false,"error":error}));
        if let Some(index) = args.iter().position(|a| a == "--report") {
            if let Some(path) = args.get(index + 1) {
                let _ = util::write_json(&PathBuf::from(path), &report);
            }
        }
        println!("{report}");
        std::process::exit(code);
    }
    let app = tauri::Builder::default()
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                diagnostics::page_loaded(webview);
            }
        })
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        stop_tasks(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let workspace = match Workspace::open(app.path().app_data_dir()?, app.path().resource_dir()?) {
                Ok(workspace) => workspace,
                Err(error) => {
                    let handle = app.handle().clone();
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                    }
                    app.dialog().message(error)
                        .title("无法打开 Auto Robot 数据")
                        .kind(MessageDialogKind::Error)
                        .show(move |_| handle.exit(1));
                    return Ok(());
                }
            };
            let core = workspace.current().map_err(std::io::Error::other)?;
            *core.app.lock().unwrap() = Some(app.handle().clone());
            app.manage(workspace.clone());
            if diagnostics::enabled() {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            let show = MenuItem::with_id(app, "show", "打开 Auto Robot", true, None::<&str>)?;
            let stop = MenuItem::with_id(
                app,
                "stop",
                "停止全部任务 (Ctrl+Alt+F12)",
                true,
                None::<&str>,
            )?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &stop, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Auto Robot · 本地自动化")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                        }
                    }
                    "stop" => stop_tasks(app),
                    "quit" => {
                        app.state::<Arc<Workspace>>().shutdown();
                        app.exit(0);
                    }
                    _ => {}
                })
                .build(app)?;
            if let Err(error) = app.global_shortcut().register("Ctrl+Alt+F12") {
                core.store
                    .put("meta", "shortcutError", &json!({"error":error.to_string()}))
                    .map_err(std::io::Error::other)?;
            }
            schedule::spawn(&workspace);
            diagnostics::arm_timeout(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            diagnostics::finish_ipc_check,
            commands::bootstrap,
            commands::list_devices,
            commands::connect_device,
            commands::reconnect_device,
            commands::pair_device,
            commands::disconnect_device,
            commands::capture_screen,
            commands::get_ui_tree,
            commands::manual_action,
            commands::touch_screen,
            commands::save_task,
            commands::delete_task,
            commands::validate_task,
            commands::save_profile,
            commands::delete_profile,
            commands::save_settings,
            commands::crop_asset,
            commands::import_asset,
            commands::import_asset_folder,
            commands::cancel_asset_import,
            commands::create_asset_folder,
            commands::delete_asset_folder,
            commands::move_asset,
            commands::asset_image,
            commands::save_match_profile,
            commands::verification_preview,
            commands::verification_start,
            commands::verification_status,
            commands::verification_action,
            commands::verification_evidence,
            commands::verification_save,
            commands::delete_asset,
            commands::inspect_frame,
            commands::list_ocr_templates,
            commands::save_ocr_template,
            commands::delete_ocr_template,
            commands::save_schedule,
            commands::delete_schedule,
            commands::start_run,
            commands::control_run,
            commands::stop_all,
            commands::list_runs,
            commands::delete_runs,
            commands::get_run_logs,
            commands::clear_run_logs,
            commands::export_task,
            commands::import_task,
            commands::cleanup_history,
            commands::open_data_dir,
            commands::change_data_dir,
            commands::cancel_data_migration
        ])
        .build(tauri::generate_context!())
        .expect("Auto Robot 启动失败");
    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(workspace) = app.try_state::<Arc<Workspace>>() {
                workspace.shutdown();
            }
        }
    });
}
