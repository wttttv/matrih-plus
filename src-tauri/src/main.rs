mod accounts;
mod match_accounts;
mod scrape_users;
mod profile_stats;
mod custom_scripts;
mod delete_reels;
mod boost_comments;
mod activity;
mod dashboard;
mod feed;
mod templates;
mod adb;
mod device_ops;
mod control;
mod materials;
mod mirror;
mod warmup;
mod tasks;
mod task_settings;
mod threads_profile;
mod threads_messages;
mod instagram_profile;
mod auto_reply;

use tauri::Manager;

#[derive(Default, Clone)]
struct Sessions {
    tasks: tokio_util::task::TaskTracker,
    closing: tokio_util::sync::CancellationToken,
}

#[tauri::command]
async fn write_clipboard(text: String) -> Result<(), String> {
    use std::process::Stdio;
    use tokio::{io::AsyncWriteExt, process::Command};
    let mut child = Command::new("/usr/bin/pbcopy")
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("Mac buffer not available")?;
    input
        .write_all(text.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    drop(input);
    if !child.wait().await.map_err(|e| e.to_string())?.success() {
        return Err("Failed to record Mac buffer".into());
    }
    Ok(())
}
fn main() {
    let mode = std::env::args().nth(1);
    if mode.as_deref()==Some("--mcp-stdio") {
        if let Err(error)=feed::stdio::run() {eprintln!("{error}");std::process::exit(1);}
        return;
    }
    let verification = mode.as_deref() == Some("--verify-background");
    let mut context = tauri::generate_context!();
    if verification {
        let config = context.config_mut();
        config.identifier = format!("{}.verify.{}", config.identifier, uuid::Uuid::new_v4().simple());
        for window in &mut config.app.windows {
            window.visible = false;
            window.focus = false;
        }
    }
    tauri::Builder::default()
        .manage(materials::api::LatestAllocations::default())
        .manage(feed::approval::Approvals::default())
        .manage(profile_stats::Runs::default())
        .manage(accounts::ExportDestination::default())
        .manage(warmup::Warmups::default())
        .manage(warmup::hooks::History::default())
        .manage(Sessions::default())
        .manage(adb::OnlineDevices::default())
        .manage(adb::DeviceCache::default())
        .manage(device_ops::Confirmations::default())
        .manage(device_ops::switch_account::unfollow_all::Scans::default())
        .manage(materials::external_rpc::Leases::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            if verification {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
                let data = handle.path().app_data_dir()?;
                eprintln!("Matrih+ verification data: {}", data.display());
            }
            tauri::async_runtime::spawn(async move {
                if let Err(e) = materials::api::serve(handle, !verification).await {
                    eprintln!("Materials Service: {e}");
                }
            });
            tauri::async_runtime::spawn(warmup::queue::run(app.handle().clone()));
            tauri::async_runtime::spawn(adb::watch(app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            auto_reply::ar_default_config,
            auto_reply::ar_state,
            auto_reply::profiles::ar_list_profiles,
            auto_reply::profiles::ar_save_profile,
            auto_reply::profiles::ar_conflicts,
            auto_reply::profiles::ar_update_profile,
            auto_reply::profiles::ar_delete_profile,
            auto_reply::profiles::ar_set_paused,
            auto_reply::rules::ar_test,
            auto_reply::schedule::ar_run_now,
            auto_reply::schedule::ar_runs,
            auto_reply::schedule::ar_resume,
            auto_reply::desk::ar_desk,
            auto_reply::desk::ar_detail,
            auto_reply::desk::ar_set_conversation,
            auto_reply::desk::ar_open_dm,
            auto_reply::desk::ar_send_manual,
            auto_reply::desk::ar_draft_reply,
            auto_reply::desk::ar_clear,
            auto_reply::desk::ar_reconcile,
            task_settings::get_work_profile_user,
            task_settings::set_work_profile_user,
            task_settings::probe_work_profile_user,
            task_settings::list_device_users,
            task_settings::load_launch_options,
            task_settings::save_launch_options,
            feed::access::feed_access_status,
            feed::access::set_feed_access,
            feed::approval::pending_feed_approvals,
            feed::approval::decide_feed_approval,
            feed::schedule::feed_plans,
            feed::schedule::save_feed_plan,
            feed::assignment::preview_feed_assignment,
            feed::assignment::create_feed_assignment,
            feed::folder::post_folder_pick,
            feed::folder::post_folder_stats,
            feed::folder::post_folder_reset,
            task_settings::load_post_profile,
            task_settings::save_post_profile,
            threads_profile::preview_instagram_profile_assignment,
            threads_profile::create_instagram_profile_assignment,
            threads_profile::preview_threads_profile_assignment,
            threads_profile::create_threads_profile_assignment,
            task_settings::load_threads_profile,
            task_settings::save_threads_profile,
            task_settings::load_warmup_profile,
            task_settings::save_warmup_profile,
            task_settings::task_close_app,
            task_settings::set_task_close_app,
            warmup::completion::warmup_completion_test,
            warmup::assignment::preview_warmup_assignment,
            warmup::assignment::create_warmup_assignment,
            warmup::hooks::list_warmup_scripts,
            warmup::hooks::save_warmup_script,
            warmup::hooks::delete_custom_script,
            custom_scripts::create_custom_script_assignment,
            threads_messages::preview_threads_message,
            threads_messages::import_threads_message_targets,
            threads_messages::create_threads_message,
            threads_messages::ledger::resolve_threads_message,
            task_settings::load_threads_message_settings,
            task_settings::save_threads_message_settings,
            boost_comments::preview_boost_comment_assignment,
            boost_comments::create_boost_comment_assignment,
            boost_comments::ledger::resolve_boost_comment,
            task_settings::load_boost_comment_settings,
            task_settings::save_boost_comment_settings,
            task_settings::load_follow_back_settings,
            task_settings::save_follow_back_settings,
            device_ops::switch_account::post_actions::preview_post_actions,
            device_ops::switch_account::post_actions::create_post_actions,
            device_ops::switch_account::super_marketing::list_super_marketing_datasets,
            device_ops::switch_account::super_marketing::get_super_marketing_dataset,
            device_ops::switch_account::super_marketing::import_super_marketing_dataset,
            device_ops::switch_account::super_marketing::change_super_marketing_dataset,
            device_ops::switch_account::super_marketing::preview_super_marketing,
            device_ops::switch_account::super_marketing::create_super_marketing,
            device_ops::switch_account::super_marketing::resolve_super_marketing_legacy_review,
            task_settings::load_super_marketing_settings,
            task_settings::save_super_marketing_settings,
            device_ops::switch_account::unfollow_all::preview_unfollow_all,
            device_ops::switch_account::unfollow_all::create_unfollow_all,
            device_ops::switch_account::unfollow_all::stop_unfollow_all_scan,
            device_ops::switch_account::unfollow_all::scheduled::read_scheduled_unfollow,
            device_ops::switch_account::unfollow_all::scheduled::approve_scheduled_unfollow,
            device_ops::switch_account::profile_actions::preview_profile_actions,
            device_ops::switch_account::profile_actions::create_profile_actions,
            device_ops::switch_account::follow_back::preview_follow_back,
            device_ops::switch_account::follow_back::create_follow_back,
            delete_reels::create_delete_reel_assignment,
            delete_reels::preview_delete_reel_assignment,
            delete_reels::ledger::resolve_reel_deletion,
            task_settings::load_delete_reel_settings,
            task_settings::save_delete_reel_settings,
            warmup::plans::save_warmup_plan,
            dashboard::get_dashboard_stats,
            activity::get_activity_log_paged,
            activity::delete_activity_log,
            activity::delete_all_activity_log,
            activity::activity_task,
            templates::list_schedule_templates_paged,
            templates::get_schedule_template,
            templates::save_schedule_template,
            templates::change_schedule_template,
            warmup::plans::list_warmup_plans,
            warmup::plans::warmup_primary_groups,
            warmup::plans::warmup_set_primary_group,
            warmup::queue::stop_tasks, feed::delivery::resolve_publication,tasks::retry_task, tasks::retry_all_tasks, tasks::list_tasks_paged, tasks::get_task_log, tasks::task_counts,tasks::task_overview, tasks::delete_task, tasks::delete_all_tasks,
            warmup::queue::warmup_queue_options,
            warmup::queue::warmup_task_log,
            feed::rotation::get_rotation,
            feed::rotation::save_rotation,
            feed::rotation::remove_rotation,
            feed::rotation::missing_rotations,
            warmup::assignment::get_devices_without_bound_accounts,
            match_accounts::create_match_tasks, match_accounts::preview_match_tasks,
            device_ops::switch_account::list_switch_accounts,
            device_ops::switch_account::preview_switch_account,
            device_ops::switch_account::create_switch_account,
            device_ops::switch_account::login::preview_account_login,
            device_ops::switch_account::login::create_account_login,
            match_accounts::account_match_review, match_accounts::confirm_account_match,
            scrape_users::scrape_now, scrape_users::preview_scrape_now,
            scrape_users::open_scrape_download, scrape_users::open_scrape_result,
            task_settings::load_scrape_users_settings, task_settings::save_scrape_users_settings,
            feed::rotation::test_rotation,
            task_settings::assistant_settings,
            task_settings::save_assistant_settings,
            warmup::compose::assistant_status,
            warmup::compose::ai_compose,
            warmup::compose::ai_compose_test,
            warmup::queue::set_warmup_queue_options,
            warmup::queue::list_warmup_tasks,
            warmup::queue::cancel_warmup_task,
            tasks::get_task_params,
            warmup::queue::warmup_task_config,
            warmup::queue::retry_warmup_task,
            warmup::queue::retry_all_warmup_tasks,
            warmup::warmup_active,
            warmup::warmup_start,
            warmup::warmup_stop,
            profile_stats::profile_collect,
            profile_stats::profile_stop,
            profile_stats::profile_history,
            accounts::accounts_list,
            accounts::account_save,
            accounts::accounts_change,
            accounts::accounts_import,
            accounts::accounts_pick_workbook,
            accounts::accounts_export_destination,
            accounts::accounts_save_workbook,
            accounts::analytics_export,
            accounts::analytics_import,
            accounts::account_profile,
            accounts::account_current_package,
            materials::gallery_push,
            materials::material_groups,
            materials::post_material_tags,
            materials::material_group_create,
            materials::material_import,
            materials::material_list,
            materials::material_field,
            materials::material_pick,
            materials::material_tag,
            materials::material_tag_items,
            materials::material_remove,
            materials::material_cleanup_preview,
            adb::devices,
            device_ops::diagnosis::preview_device_diagnostic, device_ops::diagnosis::create_device_diagnostic,
            device_ops::applications::pick_device_apks, device_ops::applications::preview_device_apps,
            device_ops::applications::run_device_apps,
            device_ops::commands::list_device_commands, device_ops::commands::save_device_command,
            device_ops::commands::delete_device_command, device_ops::commands::reset_device_commands,
            device_ops::commands::preview_device_command, device_ops::commands::run_device_command,
            mirror::mirror,
            adb::replace_text,
            write_clipboard,
            adb::open_companion,
            adb::prepare_keyboard
        ])
        .build(context)
        .expect("We failed to launch Matrih+")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                let sessions = app.state::<Sessions>();
                if !sessions.tasks.is_empty() {
                    api.prevent_exit();
                    if !sessions.closing.is_cancelled() {
                        sessions.tasks.close();
                        sessions.closing.cancel();
                        let tasks = sessions.tasks.clone();
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            tasks.wait().await;
                            app.exit(0);
                        });
                    }
                }
            }
        });
}
