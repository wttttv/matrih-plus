use super::{
    assignment, library, message, steps, Access, AppHandle, Job, MessageFormat, Options, Platform,
    StepAction, TextOrder,
};
use crate::device_ops::switch_account::{post_actions, profile_actions};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub(super) struct Run<'a> {
    pub app: &'a AppHandle,
    pub task: i64,
    pub session: &'a str,
    pub job: &'a Job,
    pub verify: bool,
    pub stop: &'a CancellationToken,
}

#[derive(PartialEq, Eq)]
pub(super) enum ResultState {
    Completed,
    Failed,
    Held,
    Pending,
}

pub(super) struct Outcome {
    pub state: ResultState,
    pub detail: String,
}

#[derive(Clone, Copy)]
enum Executor {
    Profile,
    Post,
    Message,
}

impl Run<'_> {
    fn step_options(&self) -> Options {
        let mut options = self.job.options.clone();
        options.rotate_proxy = false;
        options.close_app = false;
        options.before_task_custom_script_id = None;
        options.dialog_wait_time = 0;
        options
    }

    async fn dispatch(
        &self,
        key: steps::Key,
        config: Value,
        executor: Executor,
    ) -> Result<Outcome, String> {
        if self.stop.is_cancelled() {
            return Err("Campaign halted".into());
        }
        let (parent, parent_session, serial, verify) = (
            self.task,
            self.session.to_owned(),
            self.job.target.serial.clone(),
            self.verify,
        );
        let work = library(self.app.clone(), move |lib| {
            steps::begin(
                &mut lib.db,
                parent,
                &parent_session,
                &key,
                &serial,
                config,
                verify,
            )
        })
        .await?;
        let (state, detail) = match work {
            steps::Work::Recorded { status, detail } => (status, detail),
            steps::Work::Run {
                task,
                session,
                config,
            } => {
                let result = crate::activity::TASK_SESSION
                    .scope(session.clone(), async {
                        match executor {
                            Executor::Profile => {
                                profile_actions::execute(
                                    self.app, task, config, &session, self.stop,
                                )
                                .await
                            }
                            Executor::Post => {
                                post_actions::execute(self.app, task, config, &session, self.stop)
                                    .await
                            }
                            Executor::Message => {
                                message::execute(self.app, task, config, &session, self.stop).await
                            }
                        }
                    })
                    .await;
                let fallback = if self.stop.is_cancelled() {
                    "cancelled"
                } else if result.is_ok() {
                    "completed"
                } else {
                    "failed"
                };
                let detail = match result {
                    Ok(value) | Err(value) => value,
                };
                library(self.app.clone(), move |lib| {
                    steps::finish(
                        &mut lib.db,
                        parent,
                        task,
                        &session,
                        |tx, id| match executor {
                            Executor::Profile => profile_actions::settle(tx, id, fallback, &detail),
                            Executor::Post => post_actions::settle(tx, id, fallback, &detail),
                            Executor::Message => message::settle(tx, id, fallback, &detail),
                        },
                    )
                })
                .await?
            }
        };
        Ok(Outcome {
            detail,
            state: match state.as_str() {
                "completed" => ResultState::Completed,
                "uncertain" => ResultState::Held,
                "pending" => ResultState::Pending,
                _ => ResultState::Failed,
            },
        })
    }

    pub(super) async fn profile(
        &self,
        target_index: usize,
        action: StepAction,
    ) -> Result<Outcome, String> {
        let recipient = &self.job.entries[target_index].value;
        if action == StepAction::Message {
            return self.message(target_index, recipient).await;
        }
        let action_name = match action {
            StepAction::Follow => "follow",
            StepAction::Unfollow => "unfollow",
            _ => return Err("An unacceptable step in the chain of actions with a profile".into()),
        };
        let access = match self.job.settings.access_method {
            Access::Search => "search",
            Access::Direct => "direct",
        };
        if assignment::normalized_handle(recipient).as_deref() == Some(&self.job.target.username) {
            return Ok(Outcome {
                state: ResultState::Failed,
                detail: "Performer and purpose match".into(),
            });
        }
        let config = profile_actions::campaign_step(
            self.step_options(),
            self.job.target.clone(),
            recipient,
            access,
            action_name,
        )?;
        self.dispatch(
            steps::Key {
                target_index,
                repeat: 0,
                post: None,
                action,
            },
            config,
            Executor::Profile,
        )
        .await
    }

    async fn message(&self, index: usize, recipient: &str) -> Result<Outcome, String> {
        let key = steps::Key {
            target_index: index,
            repeat: 0,
            post: None,
            action: StepAction::Message,
        };
        let parent = self.task;
        let lookup = key.clone();
        let existing = library(self.app.clone(), move |lib| {
            steps::snapshot(&lib.db, parent, &lookup)
        })
        .await?;
        let config = if let Some(config) = existing {
            config
        } else if self.verify {
            return Ok(Outcome {
                state: ResultState::Pending,
                detail: "The step hasn't started yet".into(),
            });
        } else {
            let text = self.message_text(index, recipient).await?;
            message::config(
                self.step_options(),
                self.job.target.clone(),
                recipient,
                self.job.settings.access_method,
                text,
            )?
        };
        self.dispatch(key, config, Executor::Message).await
    }

    async fn message_text(&self, index: usize, recipient: &str) -> Result<String, String> {
        let settings = &self.job.settings.dm_settings;
        let sender = &self.job.target.username;
        let replace = |text: &str| {
            text.replace("{sender_username}", sender)
                .replace("{username}", recipient)
        };
        let manual = match settings.message_format {
            MessageFormat::Multiline => select_line(
                &settings.message_contents,
                settings.message_order,
                self.job.target_job_counts[index],
            )
            .map(|line| replace(line).replace("###", "\n"))
            .unwrap_or_default(),
            MessageFormat::Spintax => {
                crate::feed::caption::expand(&replace(settings.message_contents.trim()))
            }
        };
        let text = if settings.generate_by_chatgpt {
            let brief = if !settings.chatgpt_prompt.trim().is_empty() {
                replace(settings.chatgpt_prompt.trim())
            } else if self.job.options.platform == Platform::Instagram {
                replace(settings.message_contents.trim())
            } else {
                manual
            };
            let service = crate::warmup::compose::settings(self.app.clone())?;
            let text = tokio::select! { biased;
                _ = self.stop.cancelled() => return Err("Campaign halted".into()),
                response = crate::warmup::compose::complete(&service,"Write one concise direct message. Return only the message text.",&brief,60) => response,
            }.map_err(|_|"The model did not prepare a personal message".to_owned())?;
            replace(text.trim())
        } else {
            manual
        };
        if text.trim().is_empty() {
            return Err("The text of the personal message is empty".into());
        }
        Ok(if settings.insert_emoji {
            crate::warmup::text::with_emoji(&text)
        } else {
            text
        })
    }

    pub(super) async fn post(
        &self,
        target_index: usize,
        repeat: usize,
        url: &str,
        action: StepAction,
        generated_comment: Option<String>,
    ) -> Result<Outcome, String> {
        let action_name = match action {
            StepAction::View => "view",
            StepAction::Like => "like",
            StepAction::Favorite => "favorite",
            StepAction::Repost => "repost",
            StepAction::Comment => "comment",
            _ => return Err("An unacceptable step in the chain of action with publication".into()),
        };
        let watch_seconds = if action == StepAction::View {
            let [minimum, maximum] = self.job.settings.post_settings.view_durations;
            crate::warmup::choose(minimum, maximum).max(1)
        } else {
            0
        };
        let comment = if action == StepAction::Comment {
            let settings = &self.job.settings.comment_settings;
            let selected = generated_comment.or_else(|| {
                select_line(
                    &settings.comment_content,
                    settings.comment_order,
                    self.job.target_job_counts[target_index],
                )
                .map(str::to_owned)
            });
            selected.map(|text| {
                if settings.insert_emoji {
                    crate::warmup::text::with_emoji(&text)
                } else {
                    text
                }
            })
        } else {
            None
        };
        let post = post_actions::post_url(url, self.job.options.platform)?;
        let config = post_actions::campaign_step(
            self.step_options(),
            self.job.target.clone(),
            &post.url,
            action_name,
            watch_seconds,
            comment,
        )?;
        self.dispatch(
            steps::Key {
                target_index,
                repeat,
                post: Some(post.code),
                action,
            },
            config,
            Executor::Post,
        )
        .await
    }
}

fn select_line(text: &str, order: TextOrder, ordinal: usize) -> Option<&str> {
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let index = match order {
        TextOrder::Sequential => ordinal % lines.len(),
        TextOrder::Random => crate::warmup::choose(0, lines.len() as u64 - 1) as usize,
    };
    lines.get(index).copied()
}
