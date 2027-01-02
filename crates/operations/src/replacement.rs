use std::path::PathBuf;

use time::OffsetDateTime;

use crate::Cancellation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Succeeded,
    Canceled,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Content {
    New,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Removal {
    Removed,
    Untouched(String),
    Unknown(String),
}

pub(crate) trait Replacement {
    async fn rehearse(&self, content: Content) -> Outcome;
    async fn save_current(&mut self) -> Result<PathBuf, Outcome>;
    async fn remove_current(&self) -> Removal;
    async fn fill(&self, content: Content) -> Outcome;
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Replaced {
    pub(crate) outcome: Outcome,
    pub(crate) previous: Option<PathBuf>,
}

pub(crate) fn rehearsal_name() -> String {
    format!(
        "dbu_trial_{}",
        OffsetDateTime::now_utc().unix_timestamp_nanos()
    )
}

pub(crate) async fn replace<R: Replacement>(
    steps: &mut R,
    name: &str,
    cancellation: &Cancellation,
) -> Replaced {
    let unchanged = |outcome, previous| Replaced {
        outcome: match outcome {
            Outcome::Failed(message) => {
                Outcome::Failed(format!("{message}; o banco {name} não foi alterado"))
            }
            other => other,
        },
        previous,
    };
    let rehearsed = steps.rehearse(Content::New).await;
    if rehearsed != Outcome::Succeeded {
        return unchanged(rehearsed, None);
    }
    let saved = match steps.save_current().await {
        Ok(path) => path,
        Err(outcome) => return unchanged(outcome, None),
    };
    let rehearsed = steps.rehearse(Content::Previous).await;
    if rehearsed != Outcome::Succeeded {
        return unchanged(rehearsed, Some(saved));
    }
    if cancellation.is_canceled() {
        return unchanged(Outcome::Canceled, Some(saved));
    }
    let outcome = match steps.remove_current().await {
        Removal::Removed => steps.fill(Content::New).await,
        Removal::Untouched(message) => {
            return unchanged(Outcome::Failed(message), Some(saved));
        }
        Removal::Unknown(message) => Outcome::Failed(message),
    };
    if outcome == Outcome::Succeeded {
        return Replaced {
            outcome,
            previous: Some(saved),
        };
    }
    let outcome = match (steps.fill(Content::Previous).await, outcome) {
        (Outcome::Succeeded, Outcome::Failed(message)) => Outcome::Failed(format!(
            "{message}; o banco {name} foi devolvido à versão anterior"
        )),
        (Outcome::Succeeded, other) => other,
        (undone, outcome) => {
            let cause = match outcome {
                Outcome::Failed(message) => message,
                _ => "restore cancelado".to_owned(),
            };
            let undone = match undone {
                Outcome::Failed(message) => message,
                _ => "operação interrompida".to_owned(),
            };
            Outcome::Failed(format!(
                "{cause}; ATENÇÃO: não foi possível devolver {name} à versão anterior ({undone}); restaure a cópia salva em {}",
                saved.display()
            ))
        }
    };
    Replaced {
        outcome,
        previous: Some(saved),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const SAVED: &str = "/backups/app.sql";

    struct Fake {
        calls: Mutex<Vec<&'static str>>,
        rehearse_new: Outcome,
        rehearse_previous: Outcome,
        save: Option<Outcome>,
        remove: Removal,
        fill_new: Outcome,
        fill_previous: Outcome,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                rehearse_new: Outcome::Succeeded,
                rehearse_previous: Outcome::Succeeded,
                save: None,
                remove: Removal::Removed,
                fill_new: Outcome::Succeeded,
                fill_previous: Outcome::Succeeded,
            }
        }
    }

    impl Fake {
        fn called(&self, step: &'static str) {
            self.calls.lock().unwrap().push(step);
        }

        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Replacement for Fake {
        async fn rehearse(&self, content: Content) -> Outcome {
            match content {
                Content::New => {
                    self.called("rehearse new");
                    self.rehearse_new.clone()
                }
                Content::Previous => {
                    self.called("rehearse previous");
                    self.rehearse_previous.clone()
                }
            }
        }

        async fn save_current(&mut self) -> Result<PathBuf, Outcome> {
            self.called("save");
            self.save
                .clone()
                .map_or_else(|| Ok(PathBuf::from(SAVED)), Err)
        }

        async fn remove_current(&self) -> Removal {
            self.called("remove");
            self.remove.clone()
        }

        async fn fill(&self, content: Content) -> Outcome {
            match content {
                Content::New => {
                    self.called("fill new");
                    self.fill_new.clone()
                }
                Content::Previous => {
                    self.called("fill previous");
                    self.fill_previous.clone()
                }
            }
        }
    }

    fn failed(message: &str) -> Outcome {
        Outcome::Failed(message.to_owned())
    }

    fn message(replaced: &Replaced) -> &str {
        match &replaced.outcome {
            Outcome::Failed(message) => message,
            other => panic!("falha esperada, veio {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_current_version_is_saved_and_tested_before_it_is_removed() {
        let mut steps = Fake::default();
        let replaced = replace(&mut steps, "app", &Cancellation::new()).await;

        assert_eq!(replaced.outcome, Outcome::Succeeded);
        assert_eq!(replaced.previous, Some(PathBuf::from(SAVED)));
        assert_eq!(
            steps.calls(),
            [
                "rehearse new",
                "save",
                "rehearse previous",
                "remove",
                "fill new"
            ]
        );
    }

    #[tokio::test]
    async fn nothing_is_removed_when_an_earlier_step_does_not_succeed() {
        let canceled = Cancellation::new();
        canceled.cancel();
        let cases = [
            (
                Fake {
                    rehearse_new: failed("dump ruim"),
                    ..Fake::default()
                },
                Cancellation::new(),
            ),
            (
                Fake {
                    save: Some(failed("sem espaço")),
                    ..Fake::default()
                },
                Cancellation::new(),
            ),
            (
                Fake {
                    rehearse_previous: failed("cópia ruim"),
                    ..Fake::default()
                },
                Cancellation::new(),
            ),
            (Fake::default(), canceled),
        ];
        for (mut steps, cancellation) in cases {
            let replaced = replace(&mut steps, "app", &cancellation).await;
            assert_ne!(replaced.outcome, Outcome::Succeeded);
            assert!(!steps.calls().contains(&"remove"), "{:?}", steps.calls());
        }
    }

    #[tokio::test]
    async fn a_failure_after_the_removal_brings_the_previous_version_back() {
        for (remove, fill_new) in [
            (Removal::Removed, failed("caiu")),
            (Removal::Unknown("caiu".to_owned()), Outcome::Succeeded),
        ] {
            let mut steps = Fake {
                remove,
                fill_new,
                ..Fake::default()
            };
            let replaced = replace(&mut steps, "app", &Cancellation::new()).await;
            assert_eq!(steps.calls().last(), Some(&"fill previous"));
            assert!(message(&replaced).contains("devolvido à versão anterior"));
        }

        let mut steps = Fake {
            fill_new: Outcome::Canceled,
            ..Fake::default()
        };
        let replaced = replace(&mut steps, "app", &Cancellation::new()).await;
        assert_eq!(replaced.outcome, Outcome::Canceled);
        assert_eq!(steps.calls().last(), Some(&"fill previous"));
    }

    #[tokio::test]
    async fn an_untouched_database_is_not_refilled() {
        let mut steps = Fake {
            remove: Removal::Untouched("bloqueado".to_owned()),
            ..Fake::default()
        };
        let replaced = replace(&mut steps, "app", &Cancellation::new()).await;
        assert!(message(&replaced).contains("não foi alterado"));
        assert_eq!(steps.calls().last(), Some(&"remove"));
    }

    #[tokio::test]
    async fn the_saved_copy_is_named_when_the_previous_version_cannot_come_back() {
        let mut steps = Fake {
            fill_new: Outcome::Canceled,
            fill_previous: failed("servidor caiu"),
            ..Fake::default()
        };
        let replaced = replace(&mut steps, "app", &Cancellation::new()).await;
        assert!(message(&replaced).contains("ATENÇÃO"));
        assert!(message(&replaced).contains(SAVED));
    }
}
