mod engine;
mod fast_probe;
mod ffmpeg;
mod models;
mod paths;
mod system;
mod thumbs;
mod updater;
mod win_native;

use std::path::PathBuf;

use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

use crate::engine::EngineHandle;
use crate::models::{
    AppSettings, BootstrapPayload, FfmpegUpdateInfo, FfmpegUpdateResult, QueueSnapshot,
    QueueSortMode, RescanReport, UpdateInfo,
};
use crate::paths::AppPaths;

#[tauri::command]
async fn get_bootstrap(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<BootstrapPayload, String> {
    engine.ensure_probing_started(&app).await;
    Ok(BootstrapPayload {
        system: engine.get_system().await,
        settings: engine.get_settings().await,
        queue: engine.snapshot().await,
    })
}

#[tauri::command]
async fn add_paths(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    paths: Vec<String>,
) -> Result<usize, String> {
    engine.add_paths(&app, paths).await
}

#[tauri::command]
async fn remove_item(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    id: String,
) -> Result<(), String> {
    engine.remove_item(&app, &id).await
}

#[tauri::command]
async fn requeue_item(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    id: String,
) -> Result<(), String> {
    engine.requeue_item(&app, &id).await
}

#[tauri::command]
async fn clear_finished(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.clear_finished(&app).await;
    Ok(())
}

#[tauri::command]
async fn clear_all(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.clear_all(&app).await
}

#[tauri::command]
async fn new_queue(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.new_queue(&app).await
}

#[tauri::command]
async fn switch_queue(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    id: String,
) -> Result<(), String> {
    engine.switch_queue(&app, &id).await
}

#[tauri::command]
async fn rename_queue(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    id: String,
    name: String,
) -> Result<(), String> {
    engine.rename_queue(&app, &id, &name).await
}

#[tauri::command]
async fn delete_queue(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    id: String,
) -> Result<(), String> {
    engine.delete_queue(&app, &id).await
}

#[tauri::command]
async fn clear_completed_queues(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<usize, String> {
    engine.clear_completed_queues(&app).await
}

#[tauri::command]
async fn rescan_queue_folders(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<RescanReport, String> {
    engine.rescan_queue_folders(&app).await
}

#[tauri::command]
async fn sort_queue(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    mode: QueueSortMode,
) -> Result<(), String> {
    engine.sort_queue(&app, mode).await;
    Ok(())
}

#[tauri::command]
async fn remove_already_av1(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<usize, String> {
    Ok(engine.remove_already_av1(&app).await)
}

#[tauri::command]
async fn get_thumbnail(
    engine: State<'_, EngineHandle>,
    item_id: String,
) -> Result<Option<String>, String> {
    engine.get_thumbnail(&item_id).await
}

#[tauri::command]
async fn clear_thumbnail_cache(engine: State<'_, EngineHandle>) -> Result<usize, String> {
    engine.clear_thumbnail_cache()
}

#[tauri::command]
async fn start_queue(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.start_queue(&app).await
}

#[tauri::command]
async fn pause_all(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.pause_all(&app).await;
    Ok(())
}

#[tauri::command]
async fn resume_all(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.resume_all(&app).await;
    Ok(())
}

#[tauri::command]
async fn toggle_worker_pause(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    worker_id: usize,
) -> Result<(), String> {
    engine.toggle_worker_pause(&app, worker_id).await;
    Ok(())
}

#[tauri::command]
async fn skip_worker(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    worker_id: usize,
) -> Result<(), String> {
    engine.skip_worker(&app, worker_id).await;
    Ok(())
}

#[tauri::command]
async fn stop_queue(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.stop_queue(&app).await;
    Ok(())
}

#[tauri::command]
async fn toggle_stop_after_current(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<bool, String> {
    Ok(engine.toggle_stop_after_current(&app).await)
}

#[tauri::command]
async fn update_settings(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    engine.update_settings(&app, settings).await
}

#[tauri::command]
async fn reset_settings(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<AppSettings, String> {
    // Preserve user's saved custom presets so Reset Defaults never wipes their preset library
    let existing = engine.get_settings().await;
    let mut defaults = AppSettings::default();
    defaults.custom_presets = existing.custom_presets;
    engine.update_settings(&app, defaults).await
}

#[tauri::command]
async fn get_queue(engine: State<'_, EngineHandle>) -> Result<QueueSnapshot, String> {
    Ok(engine.snapshot().await)
}

#[tauri::command]
async fn reveal_path(path: String) -> Result<(), String> {
    win_native::reveal_in_explorer(&PathBuf::from(path))
}

#[tauri::command]
async fn open_file(path: String) -> Result<(), String> {
    win_native::open_with_default_app(&PathBuf::from(path))
}

#[tauri::command]
async fn check_app_update() -> Result<UpdateInfo, String> {
    updater::check_app_update().await
}

#[tauri::command]
async fn install_app_update(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    if engine.is_running().await {
        return Err("Stop or wait for active encodes before installing an update.".into());
    }
    updater::install_app_update(&app, engine.paths()).await
}

#[tauri::command]
async fn check_ffmpeg_update(
    engine: State<'_, EngineHandle>,
) -> Result<FfmpegUpdateInfo, String> {
    updater::check_ffmpeg_update(engine.paths()).await
}

#[tauri::command]
async fn update_ffmpeg(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
    force: Option<bool>,
) -> Result<FfmpegUpdateResult, String> {
    if engine.is_running().await {
        return Err("Stop active encodes before updating FFmpeg.".into());
    }
    let (message, updated) = updater::update_ffmpeg_essential(
        &app,
        engine.paths(),
        engine.bin_lock(),
        force.unwrap_or(false),
    )
    .await?;
    let system = engine.refresh_system().await;
    Ok(FfmpegUpdateResult {
        system,
        message,
        updated,
    })
}

#[tauri::command]
async fn cancel_power_action(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<(), String> {
    engine.cancel_power_action(&app).await;
    Ok(())
}

#[tauri::command]
async fn confirm_power_action(
    app: AppHandle,
    engine: State<'_, EngineHandle>,
) -> Result<(), String> {
    engine.confirm_power_action(&app).await
}

#[tauri::command]
async fn confirm_close_app(app: AppHandle, engine: State<'_, EngineHandle>) -> Result<(), String> {
    engine.approve_close();
    engine.cleanup_on_exit();
    app.exit(0);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = AppPaths::resolve();
    paths.finalize_staged_updater();
    let settings = paths.load_settings();
    let system = system::probe_system(&paths);
    let engine = EngineHandle::new(paths, settings, system);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(engine)
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let engine = window.state::<EngineHandle>();
                if engine.should_confirm_close() {
                    api.prevent_close();
                    let _ = window.emit("close-requested", ());
                } else {
                    engine.cleanup_on_exit();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap,
            add_paths,
            remove_item,
            requeue_item,
            clear_finished,
            clear_all,
            new_queue,
            switch_queue,
            rename_queue,
            delete_queue,
            clear_completed_queues,
            rescan_queue_folders,
            sort_queue,
            remove_already_av1,
            get_thumbnail,
            clear_thumbnail_cache,
            start_queue,
            pause_all,
            resume_all,
            toggle_worker_pause,
            skip_worker,
            stop_queue,
            toggle_stop_after_current,
            update_settings,
            reset_settings,
            get_queue,
            reveal_path,
            open_file,
            check_app_update,
            install_app_update,
            check_ffmpeg_update,
            update_ffmpeg,
            cancel_power_action,
            confirm_power_action,
            confirm_close_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Squash Box");
}
