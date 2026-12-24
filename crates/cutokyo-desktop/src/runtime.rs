use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use cutokyo_core::{
    app::{Application, VaultStatus},
    config::RuntimePaths,
};
use cutokyo_domain::SettingsPatch;
use serde_json::Value;
use tauri::{Emitter as _, Manager as _};

use crate::service::{
    CompleteOnboardingRequest, DesktopPreferencesPatch, DesktopService, SessionFilters,
    ToolCallFilters, ToolCallSampleRequest,
};
use crate::window_size::{WindowSize, centered};

#[tauri::command]
fn desktop_capabilities() -> Value {
    DesktopService::capabilities()
}

#[tauri::command]
fn contract_snapshot() -> Result<String, String> {
    serde_json::to_string(&Application::new().contract_snapshot())
        .map_err(|error| error.to_string())
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn desktop_bootstrap(
    app: tauri::AppHandle,
    state: tauri::State<'_, DesktopService>,
) -> Result<Value, String> {
    // Refresh and "Recheck local status" also pick up sessions created since last time.
    spawn_history_import(&app);
    state.bootstrap()
}

/// Imports past sessions without blocking the window: short slices, each holding the
/// core lock briefly, with a pause between them so queries stay responsive.
/// Event telling the window that newly imported history is available.
const HISTORY_IMPORTED: &str = "history-imported";
/// Asks the window for its Settings page.
#[cfg(target_os = "macos")]
const OPEN_SETTINGS: &str = "open-settings";

/// How often native history is re-read for sessions created since the last import.
const HISTORY_REFRESH: std::time::Duration = std::time::Duration::from_secs(45);

/// How often hook events waiting in the spool are ingested while the window is open.
const SPOOL_DRAIN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Pause between drain batches so queries interleave with a large backlog.
const SPOOL_DRAIN_PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

/// How often a locked start looks whether history was unlocked.
const UNLOCK_POLL: std::time::Duration = std::time::Duration::from_millis(300);

fn spawn_history_import(app: &tauri::AppHandle) {
    if matches!(vault_status(app), Ok(VaultStatus::Locked)) {
        return;
    }
    // A focused window asks for an import even while history is still opening.
    let opened = app.try_state::<DesktopService>();
    if !opened.is_some_and(|service| service.begin_history_import()) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let service = app.state::<DesktopService>();
        let mut inserted = 0_u64;
        // The slot must come back even after a panic, or the page says "pending" until a restart.
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            loop {
                match service.import_history_slice() {
                    Ok((complete, added)) => {
                        inserted += added;
                        if complete {
                            break Ok(());
                        }
                        std::thread::sleep(std::time::Duration::from_millis(150));
                    }
                    Err(error) => break Err(error),
                }
            }
        }))
        .unwrap_or_else(|_| Err("Cutokyo hit an internal error".to_owned()));
        service.finish_history_import(outcome);
        // Open pages refresh only when the import actually brought something new.
        if inserted > 0 {
            let _ = app.emit(HISTORY_IMPORTED, inserted);
        }
    });
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn onboarding_status(state: tauri::State<'_, DesktopService>) -> Result<Value, String> {
    state.onboarding_status()
}

#[tauri::command]
async fn complete_onboarding(
    app: tauri::AppHandle,
    request: CompleteOnboardingRequest,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().complete_onboarding(request)
    })
    .await
    .map_err(|error| format!("Onboarding worker failed: {error}"))?
}

#[tauri::command]
async fn preview_capture_setup(
    app: tauri::AppHandle,
    harness: cutokyo_domain::Harness,
    operation: cutokyo_core::app::CaptureSetupOperation,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>()
            .preview_capture_setup(harness, operation)
    })
    .await
    .map_err(|error| format!("Capture setup preview worker failed: {error}"))?
}

#[tauri::command]
async fn apply_capture_setup(
    app: tauri::AppHandle,
    preview_token: String,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>()
            .apply_capture_setup(&preview_token)
    })
    .await
    .map_err(|error| format!("Capture setup worker failed: {error}"))?
}

#[tauri::command]
async fn dashboard_query(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<DesktopService>().dashboard())
        .await
        .map_err(|error| format!("Overview worker failed: {error}"))?
}

#[tauri::command]
async fn search_sessions(app: tauri::AppHandle, filters: SessionFilters) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().search_sessions(&filters)
    })
    .await
    .map_err(|error| format!("Session search worker failed: {error}"))?
}

#[tauri::command]
async fn tool_call_stats(app: tauri::AppHandle, filters: ToolCallFilters) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().tool_call_stats(&filters)
    })
    .await
    .map_err(|error| format!("Tool-call statistics worker failed: {error}"))?
}

#[tauri::command]
async fn setup_metrics(app: tauri::AppHandle, filters: ToolCallFilters) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().setup_metrics(&filters)
    })
    .await
    .map_err(|error| format!("Setup metrics worker failed: {error}"))?
}

#[tauri::command]
async fn tool_call_samples(
    app: tauri::AppHandle,
    request: ToolCallSampleRequest,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().tool_call_samples(&request)
    })
    .await
    .map_err(|error| format!("Tool-call samples worker failed: {error}"))?
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn session_detail(
    state: tauri::State<'_, DesktopService>,
    session_id: &str,
) -> Result<Value, String> {
    state.session_detail(session_id)
}

#[tauri::command]
async fn session_markdown(app: tauri::AppHandle, session_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().session_markdown(&session_id)
    })
    .await
    .map_err(|error| format!("Session export worker failed: {error}"))?
}

#[tauri::command]
async fn preview_resume(app: tauri::AppHandle, session_id: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().preview_resume(&session_id)
    })
    .await
    .map_err(|error| format!("Resume preview worker failed: {error}"))?
}

#[tauri::command]
async fn resume_session(app: tauri::AppHandle, session_id: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().resume_session(&session_id)
    })
    .await
    .map_err(|error| format!("Terminal resume worker failed: {error}"))?
}

#[tauri::command]
async fn preview_session_deletion(
    app: tauri::AppHandle,
    session_id: String,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>()
            .preview_session_deletion(&session_id)
    })
    .await
    .map_err(|error| format!("Deletion preview worker failed: {error}"))?
}

#[tauri::command]
async fn delete_session(
    app: tauri::AppHandle,
    session_id: String,
    preview_token: String,
    everywhere: bool,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>()
            .delete_session(&session_id, &preview_token, everywhere)
    })
    .await
    .map_err(|error| format!("Deletion worker failed: {error}"))?
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn preview_retention(state: tauri::State<'_, DesktopService>, days: u32) -> Result<Value, String> {
    state.preview_retention(days)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn apply_retention(
    state: tauri::State<'_, DesktopService>,
    preview_token: &str,
) -> Result<Value, String> {
    state.apply_retention(preview_token)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn delete_all_history(
    state: tauri::State<'_, DesktopService>,
    confirmation: &str,
) -> Result<Value, String> {
    state.delete_all(confirmation)
}

/// Where the vault lives. Managed before history opens, because unlocking comes first.
struct VaultDirectory(PathBuf);

fn vault_status(app: &tauri::AppHandle) -> Result<VaultStatus, String> {
    Application::new()
        .encryption_status(&app.state::<VaultDirectory>().0)
        .map_err(|error| error.message)
}

/// Runs one vault change off the main thread and reports the state it left. The
/// window reloads its data, which a locked vault had hidden.
async fn change_vault(
    app: tauri::AppHandle,
    change: impl FnOnce(&Application, &Path) -> cutokyo_domain::Result<()> + Send + 'static,
) -> Result<VaultStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&Application::new(), &app.state::<VaultDirectory>().0)
            .map_err(|error| error.message)?;
        spawn_history_import(&app);
        let _ = app.emit(HISTORY_IMPORTED, 0);
        vault_status(&app)
    })
    .await
    .map_err(|error| format!("Encryption worker failed: {error}"))?
}

#[tauri::command]
async fn encryption_status(app: tauri::AppHandle) -> Result<VaultStatus, String> {
    tauri::async_runtime::spawn_blocking(move || vault_status(&app))
        .await
        .map_err(|error| format!("Encryption worker failed: {error}"))?
}

#[tauri::command]
async fn unlock_history(app: tauri::AppHandle, passkey: String) -> Result<VaultStatus, String> {
    change_vault(app, |application, directory| {
        application.unlock_encryption(directory, passkey).map(drop)
    })
    .await
}

#[tauri::command]
async fn recover_history(
    app: tauri::AppHandle,
    recovery_key: String,
    new_passkey: String,
) -> Result<VaultStatus, String> {
    change_vault(app, |application, directory| {
        application
            .recover_encryption(directory, recovery_key, new_passkey)
            .map(drop)
    })
    .await
}

#[tauri::command]
async fn lock_history(app: tauri::AppHandle) -> Result<VaultStatus, String> {
    change_vault(app, |application, directory| {
        application.lock_encryption(directory)
    })
    .await
}

#[tauri::command]
async fn turn_on_encryption(app: tauri::AppHandle, passkey: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().turn_on_encryption(passkey)
    })
    .await
    .map_err(|error| format!("Encryption worker failed: {error}"))?
}

#[tauri::command]
async fn turn_off_encryption(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().turn_off_encryption()
    })
    .await
    .map_err(|error| format!("Encryption worker failed: {error}"))?
}

#[tauri::command]
async fn create_backup(
    app: tauri::AppHandle,
    destination: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>()
            .create_backup(destination.as_deref())
    })
    .await
    .map_err(|error| format!("Backup worker failed: {error}"))?
}

#[tauri::command]
async fn list_backups(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<DesktopService>().list_backups())
        .await
        .map_err(|error| format!("Backup listing worker failed: {error}"))?
}

#[tauri::command]
async fn preview_backup_restore(app: tauri::AppHandle, path: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().preview_backup_restore(&path)
    })
    .await
    .map_err(|error| format!("Restore preview worker failed: {error}"))?
}

#[tauri::command]
async fn restore_backup(app: tauri::AppHandle, preview_token: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().restore_backup(&preview_token)
    })
    .await
    .map_err(|error| format!("Restore worker failed: {error}"))?
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn inventory_query(state: tauri::State<'_, DesktopService>) -> Result<Value, String> {
    state.inventory()
}

#[tauri::command]
async fn check_mcp_servers(
    app: tauri::AppHandle,
    item_id: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().check_mcp_servers(item_id)
    })
    .await
    .map_err(|error| format!("MCP check worker failed: {error}"))?
}

#[expect(clippy::needless_pass_by_value, reason = "Tauri CommandArg owns State")]
#[tauri::command]
fn inventory_document(
    state: tauri::State<'_, DesktopService>,
    item_id: &str,
) -> Result<Value, String> {
    state.inventory_document(item_id)
}

#[expect(clippy::needless_pass_by_value, reason = "Tauri CommandArg owns State")]
#[tauri::command]
fn save_inventory_document(
    state: tauri::State<'_, DesktopService>,
    item_id: &str,
    revision: &str,
    content: &str,
) -> Result<Value, String> {
    state.save_inventory_document(item_id, revision, content)
}

#[expect(clippy::needless_pass_by_value, reason = "Tauri CommandArg owns State")]
#[tauri::command]
fn remove_inventory_item(
    state: tauri::State<'_, DesktopService>,
    item_id: &str,
    revision: &str,
) -> Result<Value, String> {
    state.remove_inventory_item(item_id, revision)
}

#[expect(clippy::needless_pass_by_value, reason = "Tauri CommandArg owns State")]
#[tauri::command]
fn install_inventory_item(
    state: tauri::State<'_, DesktopService>,
    item_id: &str,
    revision: &str,
    harness: cutokyo_domain::Harness,
) -> Result<Value, String> {
    state.install_inventory_item(item_id, revision, harness)
}

#[expect(clippy::needless_pass_by_value, reason = "Tauri CommandArg owns State")]
#[tauri::command]
fn copy_skills(
    state: tauri::State<'_, DesktopService>,
    from: cutokyo_domain::Harness,
    to: Vec<cutokyo_domain::Harness>,
    apply: bool,
) -> Result<Value, String> {
    state.copy_skills(from, to, apply)
}

#[expect(clippy::needless_pass_by_value, reason = "Tauri CommandArg owns State")]
#[tauri::command]
fn set_inventory_item_enabled(
    state: tauri::State<'_, DesktopService>,
    item_id: &str,
    revision: &str,
    enabled: bool,
) -> Result<Value, String> {
    state.set_inventory_item_enabled(item_id, revision, enabled)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn plugin_verification(
    state: tauri::State<'_, DesktopService>,
    item_id: &str,
) -> Result<Value, String> {
    state.plugin_verification(item_id)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn proxy_status(state: tauri::State<'_, DesktopService>) -> Result<Value, String> {
    state.proxy_status()
}

#[tauri::command]
fn preview_proxy_consent() -> Value {
    DesktopService::preview_proxy()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn set_proxy_enabled(
    state: tauri::State<'_, DesktopService>,
    enabled: bool,
    consent_token: Option<&str>,
) -> Result<Value, String> {
    state.set_proxy_enabled(enabled, consent_token)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn health_snapshot(state: tauri::State<'_, DesktopService>) -> Result<Value, String> {
    state.health()
}

// Health checks can scan the whole database, so they run off the window's thread.
#[tauri::command]
async fn retry_health_dimension(
    app: tauri::AppHandle,
    dimension_id: String,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<DesktopService>().retry_health(&dimension_id)
    })
    .await
    .map_err(|error| format!("Health retry worker failed: {error}"))?
}

#[tauri::command]
async fn run_doctor(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<DesktopService>().doctor())
        .await
        .map_err(|error| format!("Diagnostics worker failed: {error}"))?
}

#[tauri::command]
fn preview_diagnostic_bundle() -> Value {
    DesktopService::preview_bundle()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn create_diagnostic_bundle(state: tauri::State<'_, DesktopService>) -> Result<Value, String> {
    state.create_bundle()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri implements `CommandArg` for `State`, not `&State`"
)]
#[tauri::command]
fn settings_query(state: tauri::State<'_, DesktopService>) -> Result<Value, String> {
    state.settings()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri `CommandArg` requires owned `State` and `SettingsPatch` extractors"
)]
#[tauri::command]
fn patch_settings(
    state: tauri::State<'_, DesktopService>,
    patch: SettingsPatch,
) -> Result<Value, String> {
    state.patch_settings(&patch)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri `CommandArg` requires owned `State` and `DesktopPreferencesPatch` extractors"
)]
#[tauri::command]
fn patch_desktop_preferences(
    state: tauri::State<'_, DesktopService>,
    patch: DesktopPreferencesPatch,
) -> Result<Value, String> {
    state.patch_desktop_preferences(&patch)
}

#[tauri::command]
async fn check_for_updates(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<DesktopService>().check_for_updates())
        .await
        .map_err(|error| format!("Update check worker failed: {error}"))?
}

#[tauri::command]
async fn open_release_page(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<DesktopService>().open_release_page())
        .await
        .map_err(|error| format!("Release page worker failed: {error}"))?
}

/// Resolves the data and config paths, redirected into the test root for native E2E runs.
fn desktop_paths() -> Result<RuntimePaths, String> {
    #[cfg(feature = "native-e2e")]
    let native_root = crate::native_test::validated_root(
        std::env::var("CUTOKYO_DESKTOP_TEST_MODE").ok().as_deref(),
        std::env::var_os("CUTOKYO_DESKTOP_TEST_ROOT")
            .map(PathBuf::from)
            .as_deref(),
    )
    .map_err(|error| error.to_string())?;

    #[cfg(feature = "native-e2e")]
    let paths = Application::new().runtime_paths(
        Some(native_root.join("config/config.toml")),
        Some(native_root.join("data")),
    );
    #[cfg(not(feature = "native-e2e"))]
    let paths = Application::new().runtime_paths(None, None);
    paths.map_err(|error| format!("Cutokyo desktop failed: {}", error.message))
}

/// Outcome of opening local history. Every other command needs the managed service, so
/// the window calls `wait_for_history` before any of them.
#[derive(Clone, Default)]
struct Startup(Arc<OnceLock<Result<(), String>>>);

#[tauri::command]
async fn wait_for_history(startup: tauri::State<'_, Startup>) -> Result<(), String> {
    let startup = startup.inner().clone();
    tauri::async_runtime::spawn_blocking(move || startup.0.wait().clone())
        .await
        .map_err(|error| error.to_string())?
}

fn open_history(app: &tauri::AppHandle, paths: RuntimePaths) -> Result<(), String> {
    // The window asks for the passkey meanwhile; a terminal may also unlock it.
    while matches!(vault_status(app), Ok(VaultStatus::Locked)) {
        std::thread::sleep(UNLOCK_POLL);
    }
    let service = DesktopService::open(paths)?;
    #[cfg(feature = "native-e2e")]
    if let Ok(fixture) = std::env::var("CUTOKYO_DESKTOP_TEST_FIXTURE") {
        service.seed_native_test_fixture(&fixture)?;
    }
    service.reconcile_search_mcp();
    app.manage(service);
    // Asks every agent for its version, which is too slow to hold the window for.
    let handle = app.clone();
    std::thread::spawn(move || {
        if handle.state::<DesktopService>().refresh_moved_capture() {
            let _ = handle.emit(HISTORY_IMPORTED, 0);
        }
    });
    spawn_history_import(app);
    // Without capture hooks, new sessions only exist in each harness's own
    // history; re-import on a timer so they appear without a restart.
    // Unchanged transcripts are skipped by their cursors, so a quiet run is cheap.
    let handle = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(HISTORY_REFRESH);
            spawn_history_import(&handle);
        }
    });
    // Hooks keep spooling while the window is open; ingest them in short
    // batches so new prompts appear without a restart.
    let handle = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(SPOOL_DRAIN_INTERVAL);
            let service = handle.state::<DesktopService>();
            if let Ok(inserted) = service.drain_spool(SPOOL_DRAIN_PAUSE)
                && inserted > 0
            {
                let _ = handle.emit(HISTORY_IMPORTED, inserted);
            }
        }
    });
    Ok(())
}

/// Fits the standard menu bar to this app. Settings gets its usual place and
/// Cmd+,. The Help menu, which has no items, is left out. The standard Quit item
/// ends the process without asking the window, so it is replaced and Cmd+Q also
/// stops at unsaved edits.
#[cfg(target_os = "macos")]
fn adapt_menu_bar(app: &tauri::App) -> tauri::Result<()> {
    const QUIT: &str = "quit";
    const SETTINGS: &str = "settings";
    let Some(menu) = app.menu() else {
        return Ok(());
    };
    if let Some(help) = menu.get(tauri::menu::HELP_SUBMENU_ID) {
        menu.remove(&help)?;
    }
    let items = menu.items()?;
    let Some(submenu) = items.first().and_then(|item| item.as_submenu()) else {
        return Ok(());
    };
    if let Some(last) = submenu.items()?.len().checked_sub(1) {
        submenu.remove_at(last)?;
    }
    // After About and its separator.
    submenu.insert_items(
        &[
            &tauri::menu::MenuItem::with_id(app, SETTINGS, "Settings…", true, Some("Cmd+,"))?,
            &tauri::menu::PredefinedMenuItem::separator(app)?,
        ],
        2,
    )?;
    submenu.append(&tauri::menu::MenuItem::with_id(
        app,
        QUIT,
        format!("Quit {}", app.package_info().name),
        true,
        Some("Cmd+Q"),
    )?)?;
    app.on_menu_event(|app, event| {
        if event.id() == SETTINGS {
            let _ = app.emit(OPEN_SETTINGS, ());
        } else if event.id() == QUIT {
            match app.get_webview_window("main") {
                Some(window) => {
                    let _ = window.close();
                }
                None => app.exit(0),
            }
        }
    });
    Ok(())
}

/// The size to save when the app ends; the window is gone by then.
#[derive(Default)]
struct LastWindowSize(Mutex<Option<WindowSize>>);

impl LastWindowSize {
    fn lock(&self) -> MutexGuard<'_, Option<WindowSize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Gives the window the size it was last closed with, as far as the screen allows.
fn restore_window_size(app: &tauri::App, data_dir: &Path) -> tauri::Result<()> {
    let saved = WindowSize::read(data_dir);
    *app.state::<LastWindowSize>().lock() = saved;
    let (Some(saved), Some(window)) = (saved, app.get_webview_window("main")) else {
        return Ok(());
    };
    let config = app.config().app.windows.first();
    let least: tauri::LogicalSize<u32> = tauri::LogicalSize::new(
        config
            .and_then(|window| window.min_width)
            .unwrap_or_default(),
        config
            .and_then(|window| window.min_height)
            .unwrap_or_default(),
    )
    .cast();
    if let Some(monitor) = window.current_monitor()? {
        let scale = monitor.scale_factor();
        let (inner, outer) = (window.inner_size()?, window.outer_size()?);
        let area = monitor.work_area();
        // The title bar and borders.
        let frame = (
            outer.width.saturating_sub(inner.width),
            outer.height.saturating_sub(inner.height),
        );
        let most: tauri::LogicalSize<u32> = tauri::PhysicalSize::new(
            area.size.width.saturating_sub(frame.0),
            area.size.height.saturating_sub(frame.1),
        )
        .to_logical(scale);
        let (width, height) = saved.within((least.width, least.height), (most.width, most.height));
        // On Linux, `inner_size` may count a title bar that `set_size` does not.
        if cfg!(target_os = "linux")
            || inner.to_logical::<u32>(scale) != tauri::LogicalSize::new(width, height)
        {
            let size = tauri::LogicalSize::new(width, height);
            window.set_size(size)?;
            // `center` would still use the old size on macOS, which resizes later.
            let size = size.to_physical::<u32>(scale);
            window.set_position(tauri::PhysicalPosition::new(
                centered(area.position.x, area.size.width, size.width + frame.0),
                centered(area.position.y, area.size.height, size.height + frame.1),
            ))?;
        }
    }
    if saved.maximized {
        window.maximize()?;
    }
    Ok(())
}

/// The size that `set_size` needs to give this window again, or `None` in full screen.
#[cfg(not(target_os = "linux"))]
fn size_to_reopen_with(
    window: &tauri::Window,
    reported: tauri::PhysicalSize<u32>,
) -> tauri::Result<Option<tauri::LogicalSize<u32>>> {
    if window.is_fullscreen()? {
        return Ok(None);
    }
    Ok(Some(reported.to_logical(window.scale_factor()?)))
}

/// The size that `set_size` needs to give this window again, or `None` in full screen.
///
/// GTK answers both. On Wayland it draws the shadow and the title bar itself, and the
/// reported size counts them, so the window would grow each time it opens.
/// `is_fullscreen` does not see the full screen that the desktop sets.
#[cfg(target_os = "linux")]
fn size_to_reopen_with(
    window: &tauri::Window,
    _reported: tauri::PhysicalSize<u32>,
) -> tauri::Result<Option<tauri::LogicalSize<u32>>> {
    use gtk::prelude::{GtkWindowExt, WidgetExt};

    let window = window.gtk_window()?;
    if window
        .window()
        .is_some_and(|window| window.state().contains(gtk::gdk::WindowState::FULLSCREEN))
    {
        return Ok(None);
    }
    let (width, height) = window.size();
    Ok(Some(tauri::LogicalSize::new(width, height).cast()))
}

/// Keeps the window's size in memory while it is resized.
fn note_window_size(window: &tauri::Window, size: tauri::PhysicalSize<u32>) -> tauri::Result<()> {
    // Full screen and the empty size of a minimized window are not sizes to reopen with.
    if size.width == 0 || window.is_minimized()? {
        return Ok(());
    }
    let Some(size) = size_to_reopen_with(window, size)? else {
        return Ok(());
    };
    let maximized = window.is_maximized()?;
    let last = window.state::<LastWindowSize>();
    let mut last = last.lock();
    match last.as_mut() {
        Some(last) if maximized => last.maximized = true,
        _ => {
            *last = Some(WindowSize {
                width: size.width,
                height: size.height,
                maximized,
            });
        }
    }
    Ok(())
}

fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    // Coming back to the window is when someone expects the newest sessions.
    if let tauri::WindowEvent::Focused(true) = event {
        spawn_history_import(window.app_handle());
    }
    if let tauri::WindowEvent::Resized(size) = event {
        let _ = note_window_size(window, *size);
    }
    // The page may answer a close with a question about unsaved edits.
    if let tauri::WindowEvent::CloseRequested { .. } = event
        && window.is_minimized().unwrap_or(false)
    {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub(crate) fn run() -> Result<(), String> {
    let paths = desktop_paths()?;
    // Before the builder, so a native toolkit initialization panic is recorded too.
    crate::crash::install(&paths);

    let builder = tauri::Builder::default();
    #[cfg(feature = "native-e2e")]
    let builder = builder
        .plugin(tauri_plugin_wdio::init())
        .plugin(tauri_plugin_wdio_webdriver::init());

    #[cfg(feature = "native-e2e")]
    let context = tauri::generate_context!(
        capabilities = ["crates/cutokyo-desktop/test-capabilities/native-e2e.json"]
    );
    #[cfg(not(feature = "native-e2e"))]
    let context = tauri::generate_context!();

    builder
        // Before the window exists, which may report its size at once.
        .manage(LastWindowSize::default())
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            adapt_menu_bar(app)?;
            // Opening can upgrade a large history for minutes. Off the main thread, the
            // window paints and says so instead of staying black.
            let startup = Startup::default();
            app.manage(startup.clone());
            app.manage(VaultDirectory(paths.data_dir.clone()));
            // A window of the default size is better than no window.
            let _ = restore_window_size(app, &paths.data_dir);
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let _ = startup.0.set(open_history(&handle, paths));
            });
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            wait_for_history,
            encryption_status,
            unlock_history,
            recover_history,
            lock_history,
            turn_on_encryption,
            turn_off_encryption,
            contract_snapshot,
            desktop_capabilities,
            desktop_bootstrap,
            onboarding_status,
            complete_onboarding,
            preview_capture_setup,
            apply_capture_setup,
            dashboard_query,
            search_sessions,
            session_detail,
            session_markdown,
            tool_call_stats,
            tool_call_samples,
            setup_metrics,
            preview_resume,
            resume_session,
            preview_session_deletion,
            delete_session,
            preview_retention,
            apply_retention,
            delete_all_history,
            create_backup,
            list_backups,
            preview_backup_restore,
            restore_backup,
            inventory_query,
            check_mcp_servers,
            inventory_document,
            save_inventory_document,
            remove_inventory_item,
            install_inventory_item,
            copy_skills,
            set_inventory_item_enabled,
            plugin_verification,
            proxy_status,
            preview_proxy_consent,
            set_proxy_enabled,
            health_snapshot,
            retry_health_dimension,
            run_doctor,
            preview_diagnostic_bundle,
            create_diagnostic_bundle,
            settings_query,
            patch_settings,
            patch_desktop_preferences,
            check_for_updates,
            open_release_page,
        ])
        .build(context)
        .map_err(|error| format!("Cutokyo desktop failed: {error}"))?
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(size) = *app.state::<LastWindowSize>().lock()
            {
                let _ = size.save(&app.state::<VaultDirectory>().0);
            }
        });
    Ok(())
}
