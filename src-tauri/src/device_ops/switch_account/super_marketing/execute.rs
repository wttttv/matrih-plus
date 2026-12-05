use super::runner::{Outcome, ResultState, Run};
use super::{discovery, library, lifecycle, steps, AppHandle, DataType, Job, StepAction};
use crate::device_ops::switch_account::{
    ensure_agent, foreground, open_app, post_actions, scoped_selection, validate_binding,
    AgentRoute, Relay, ADB_LIMIT,
};
use serde_json::{json, Value};
use std::{collections::HashSet, time::Duration};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Totals {
    done: usize,
    failed: usize,
    held: usize,
    pending: usize,
    not_started: usize,
    unread_profiles: usize,
    released: usize,
    detail: String,
}

impl Totals {
    fn add(&mut self, result: Result<Outcome, String>) -> bool {
        match result {
            Ok(Outcome {
                state: ResultState::Completed,
                ..
            }) => {
                self.done += 1;
                true
            }
            Ok(Outcome {
                state: ResultState::Pending,
                ..
            }) => {
                self.pending += 1;
                false
            }
            Ok(Outcome {
                state: ResultState::Held,
                detail,
            }) => {
                self.held += 1;
                self.detail = detail;
                false
            }
            Ok(Outcome {
                state: ResultState::Failed,
                detail,
            })
            | Err(detail) => {
                self.failed += 1;
                self.detail = detail;
                false
            }
        }
    }
    fn note(&self) -> String {
        let mut summary = format!(
            "Confirmed steps: {} Mistakes: {} • Waiting for checks: {} • Not started: {} • Targets withdrawn: {}",
            self.done, self.failed, self.held, self.pending + self.not_started, self.released
        );
        if self.unread_profiles > 0 {
            summary.push_str(&format!(
                "Profiles with unread publications: {}",
                self.unread_profiles
            ));
        }
        if self.detail.is_empty() {
            summary
        } else {
            format!("{summary}. {}", self.detail)
        }
    }
}

async fn record(
    run: &Run<'_>,
    totals: &mut Totals,
    target: &str,
    action: &str,
    result: Result<Outcome, String>,
) -> bool {
    let detail = match &result {
        Ok(outcome) => &outcome.detail,
        Err(error) => error,
    };
    crate::device_ops::switch_account::log_step(
        run.app,
        run.task,
        run.session,
        format!("{target} · {action} · {detail}\n"),
    )
    .await;
    totals.add(result)
}

fn action_label(action: StepAction) -> &'static str {
    match action {
        StepAction::Follow => "Follow",
        StepAction::Unfollow => "Unfollow",
        StepAction::Message => "Personal message",
        StepAction::View => "Viewing",
        StepAction::Like => "Like",
        StepAction::Favorite => "Conservation",
        StepAction::Repost => "Repose",
        StepAction::Comment => "Commentary",
    }
}

async fn post_step(
    run: &Run<'_>,
    index: usize,
    repeat: usize,
    url: &str,
    action: StepAction,
) -> Result<Outcome, String> {
    let generated = if action == StepAction::Comment
        && run.job.settings.comment_settings.generate_by_chatgpt
        && !run.verify
    {
        let post = post_actions::post_url(url, run.job.options.platform)?;
        let key = steps::Key {
            target_index: index,
            repeat,
            post: Some(post.code.clone()),
            action,
        };
        let id = run.task;
        if library(run.app.clone(), move |lib| {
            steps::snapshot(&lib.db, id, &key)
        })
        .await?
        .is_some()
        {
            None
        } else {
            let caption = discovery::caption(run, &post).await?;
            let model = crate::warmup::compose::settings(run.app.clone())?;
            let answer = tokio::select! { biased;
                _=run.stop.cancelled()=>return Err("Campaign halted".into()),
                value=crate::warmup::compose::complete(&model,"Write one concise comment based on this publication. Return only the comment text.",&caption,60)=>value,
            }.map_err(|_|"The model did not prepare a comment".to_owned())?;
            if answer.trim().is_empty() {
                return Err("The model returned an empty comment".into());
            }
            Some(answer.trim().to_owned())
        }
    } else {
        None
    };
    run.post(index, repeat, url, action, generated).await
}

async fn process(run: &Run<'_>, released: &HashSet<i64>) -> Totals {
    let mut totals = Totals::default();
    let job = run.job;
    for entry in &job.entries {
        if released.contains(&entry.id) {
            totals.released += 1;
            crate::device_ops::switch_account::log_step(
                run.app,
                run.task,
                run.session,
                format!("{} • Assignment has been withdrawn\n", entry.value),
            )
            .await;
        }
    }
    let post_actions = job.settings.post_actions();
    if job.data_type == DataType::PostLinks {
        let passes = job.link_passes();
        totals.not_started = passes
            .iter()
            .filter(|(index, _)| !released.contains(&job.entries[*index].id))
            .count()
            * post_actions.len();
        let mut failed = HashSet::new();
        for (index, repeat) in passes {
            if run.stop.is_cancelled() {
                break;
            }
            if released.contains(&job.entries[index].id) || failed.contains(&index) && !run.verify {
                continue;
            }
            for &action in &post_actions {
                let url = &job.entries[index].value;
                totals.not_started -= 1;
                if !record(
                    run,
                    &mut totals,
                    url,
                    action_label(action),
                    post_step(run, index, repeat, url, action).await,
                )
                .await
                    && !run.verify
                {
                    if !job.tolerant_failures {
                        return totals;
                    }
                    failed.insert(index);
                    break;
                }
            }
        }
        return totals;
    }
    let profile_actions = job.settings.profile_actions(job.options.platform);
    let active_count = job.entries.len() - totals.released;
    totals.not_started = active_count * profile_actions.len();
    totals.unread_profiles = if post_actions.is_empty() {
        0
    } else {
        active_count
    };
    'targets: for index in 0..job.entries.len() {
        if run.stop.is_cancelled() {
            break;
        }
        if released.contains(&job.entries[index].id) {
            continue;
        }
        for &action in &profile_actions {
            totals.not_started -= 1;
            if !record(
                run,
                &mut totals,
                &job.entries[index].value,
                action_label(action),
                run.profile(index, action).await,
            )
            .await
                && !run.verify
            {
                if !job.tolerant_failures {
                    break 'targets;
                }
                continue 'targets;
            }
        }
        if post_actions.is_empty() {
            continue;
        }
        let posts = match discovery::posts(run, index).await {
            Ok(posts) if posts.is_empty() && run.verify => continue,
            Ok(posts) => posts,
            Err(error) => {
                record(
                    run,
                    &mut totals,
                    &job.entries[index].value,
                    "Reading publications",
                    Err(error),
                )
                .await;
                if job.tolerant_failures || run.verify {
                    continue;
                }
                break;
            }
        };
        let repeats = if job.settings.features.boost_posts {
            job.settings.post_settings.repeat_times
        } else {
            1
        };
        totals.unread_profiles -= 1;
        totals.not_started += repeats * posts.len() * post_actions.len();
        for repeat in 0..repeats {
            for url in &posts {
                for &action in &post_actions {
                    if run.stop.is_cancelled() {
                        break 'targets;
                    }
                    totals.not_started -= 1;
                    if !record(
                        run,
                        &mut totals,
                        url,
                        action_label(action),
                        post_step(run, index, repeat, url, action).await,
                    )
                    .await
                        && !run.verify
                    {
                        if !job.tolerant_failures {
                            break 'targets;
                        }
                        continue 'targets;
                    }
                }
            }
        }
    }
    totals
}

pub(crate) async fn run(
    app: &AppHandle,
    task: i64,
    config: Value,
    session: &str,
    stop: &CancellationToken,
) -> Result<String, String> {
    if !config["campaign_review"].is_null() {
        return Err("Old assignment awaits operator's decision".into());
    }
    let mut job: Job = serde_json::from_value(config["campaign"].clone())
        .map_err(|_| "There's no saved plan in the campaign line")?;
    job.options = job.options.checked()?;
    job.settings = job.settings.checked(job.data_type, job.options.platform)?;
    if job.entries.is_empty()
        || job.entries.len() != job.target_job_counts.len()
        || config["username"] != job.target.username
        || config["platform"] != json!(job.options.platform)
        || config["package"] != job.target.package
    {
        return Err("The campaign's retained purpose changed".into());
    }
    let key = session.to_owned();
    let (campaign, entry_ids) = (
        job.campaign_id.clone(),
        job.entries.iter().map(|entry| entry.id).collect::<Vec<_>>(),
    );
    let (verify, prepared, released) = library(app.clone(), move |lib| {
        steps::parent_active(&lib.db, task, &key)?;
        let verify = lifecycle::held(&lib.db, task)?;
        let mut released = lifecycle::released(&lib.db, &campaign)?;
        if verify && !released.is_empty() {
            for index in lifecycle::verification_targets(&lib.db, task)? {
                if let Some(entry) = usize::try_from(index)
                    .ok()
                    .and_then(|index| entry_ids.get(index))
                {
                    released.remove(entry);
                }
            }
        }
        Ok((verify, lifecycle::prepared(&lib.db, task)?, released))
    })
    .await?;
    if !verify && !config["campaign_review_after_readback"].is_null() {
        return Err("Old assignment awaits operator's decision".into());
    }
    if !verify && job.entries.iter().all(|entry| released.contains(&entry.id)) {
        let note = "All assignments in this task have been withdrawn".to_owned();
        let (key, saved) = (session.to_owned(), note.clone());
        library(app.clone(), move |lib| {
            lifecycle::save_progress(&mut lib.db, task, &key, Some(&saved))
        })
        .await?;
        return Ok(note);
    }
    let (devices, _) = scoped_selection(app, std::slice::from_ref(&job.target.serial)).await?;
    let device = devices
        .first()
        .ok_or("Device or work profile not available")?;
    let route = AgentRoute {
        port: crate::adb::server_port(),
        transport_id: device.device.transport_id,
    };
    let prepare = async {
        validate_binding(app, device, &job.options, &job.target).await?;
        if !verify && !prepared && job.options.rotate_proxy {
            crate::feed::rotation::before(
                app,
                &device.device.transport,
                Some(&job.target.username),
            )
            .await?;
        }
        ensure_agent(
            app,
            device,
            &job.options,
            &job.target,
            route,
            stop,
            super::AGENT_VERSION,
        )
        .await?;
        if !verify && !prepared {
            if let Some(script) = job.options.before_task_custom_script_id {
                let relay = Relay::open(route).await?;
                crate::warmup::hooks::before_script_on_transport(
                    route.transport_id,
                    relay.port,
                    app,
                    &device.device.transport,
                    &job.target.package,
                    job.options.platform.name(),
                    Some(&job.target.username),
                    Some(script),
                    job.options.before_task_wait_secs,
                    job.options.before_task_continue_on_error,
                )
                .await?;
            }
            validate_binding(app, device, &job.options, &job.target).await?;
            open_app(device, &job.target.package).await?;
            tokio::time::sleep(Duration::from_secs(job.options.dialog_wait_time)).await;
            let key = session.to_owned();
            library(app.clone(), move |lib| {
                lifecycle::save_progress(&mut lib.db, task, &key, None)
            })
            .await?;
        }
        Ok::<(), String>(())
    };
    tokio::select! {biased;_=stop.cancelled()=>return Err("Campaign halted".into()),result=prepare=>result?,}
    let totals = process(
        &Run {
            app,
            task,
            session,
            job: &job,
            verify,
            stop,
        },
        &released,
    )
    .await;
    if stop.is_cancelled() {
        return Err("Campaign halted".into());
    }
    if totals.failed + totals.held + totals.pending + totals.not_started + totals.unread_profiles
        > 0
    {
        return Err(totals.note());
    }
    if !verify {
        let close = async {
            tokio::time::sleep(Duration::from_secs(job.settings.task_finish_wait_time)).await;
            if job.options.close_app {
                validate_binding(app, device, &job.options, &job.target).await?;
                foreground(device, &job.target.package).await?;
                let user = job.target.android_user.to_string();
                let result = device
                    .device
                    .adb(
                        &[
                            "shell",
                            "am",
                            "force-stop",
                            "--user",
                            &user,
                            &job.target.package,
                        ],
                        ADB_LIMIT,
                    )
                    .await?;
                if ["Error", "Exception", "Permission Denial"]
                    .iter()
                    .any(|marker| result.contains(marker))
                {
                    return Err("Android has not confirmed the closure of the application".into());
                }
            }
            Ok::<(), String>(())
        };
        tokio::select! {biased;_=stop.cancelled()=>return Err("Campaign halted".into()),
        result=close=>if let Err(error)=result {crate::device_ops::switch_account::log_step(app,task,session,error).await;},}
    }
    let note = totals.note();
    let (key, saved) = (session.to_owned(), note.clone());
    library(app.clone(), move |lib| {
        lifecycle::save_progress(&mut lib.db, task, &key, Some(&saved))
    })
    .await?;
    Ok(note)
}
