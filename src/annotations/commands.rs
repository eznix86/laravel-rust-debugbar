use std::time::Duration;

use laravel::console::{Console, clap};
use laravel::container::Inject;

use super::{AnnotationStatus, AnnotationStore, SKILL, Watcher, markdown, pending};
use crate::history::History;

/// Show the pending annotations as markdown, so an agent can act on them.
#[derive(clap::Parser)]
#[command(name = "debugbar:annotations")]
pub struct Annotations {
    /// Include the resolved annotations.
    #[arg(long)]
    all: bool,
    /// Print the annotations as JSON.
    #[arg(long)]
    json: bool,
}

#[laravel::console::command]
impl Annotations {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<u8> {
        let Some(store) = store_of(console, &history) else {
            return Ok(1);
        };
        let mut annotations = store.annotations().await?;
        if !self.all {
            annotations = pending(annotations);
        }

        if self.json {
            console.line(serde_json::to_string_pretty(&annotations)?);
        } else if annotations.is_empty() {
            console.info("There are no pending annotations.");
        } else {
            console.line(markdown(&annotations).trim_end());
        }

        Ok(0)
    }
}

/// Mark one annotation, or all pending ones, as resolved.
#[derive(clap::Parser)]
#[command(name = "debugbar:annotations:resolve")]
pub struct ResolveAnnotation {
    /// The annotation's ID, or `all`.
    id: String,
}

#[laravel::console::command]
impl ResolveAnnotation {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<u8> {
        let Some(store) = store_of(console, &history) else {
            return Ok(1);
        };
        let annotations = store.annotations().await?;
        let chosen = match self.id.as_str() {
            "all" => annotations,
            id => match annotations
                .into_iter()
                .find(|annotation| annotation.id.to_string() == id)
            {
                Some(found) => vec![found],
                None => {
                    console.error(format!("The debugbar has no annotation `{id}`."));
                    return Ok(1);
                }
            },
        };

        let resolved = pending(chosen);
        for mut annotation in resolved.iter().cloned() {
            annotation.set_status(AnnotationStatus::Resolved);
            store.save_annotation(&annotation).await?;
        }
        console.info(match resolved.len() {
            1 => "1 annotation resolved.".to_owned(),
            count => format!("{count} annotations resolved."),
        });

        Ok(0)
    }
}

/// Print the pending annotations, then each new one as it is saved, until stopped.
#[derive(clap::Parser)]
#[command(name = "debugbar:annotations:watch")]
pub struct WatchAnnotations {
    /// How many seconds to wait between two reads of the annotations.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    interval: u64,
    /// Print one JSON object per line instead of markdown.
    #[arg(long)]
    json: bool,
}

#[laravel::console::command(long_running)]
impl WatchAnnotations {
    async fn handle(self, console: &mut Console, history: Inject<History>) -> laravel::Result<u8> {
        let Some(store) = store_of(console, &history) else {
            return Ok(1);
        };
        let shutdown = console.trap_shutdown()?;
        let mut watcher = Watcher::default();
        let mut printed = 0;
        console.info("Watching for annotations. Press Ctrl+C to stop.");

        loop {
            for annotation in watcher.unseen(store.annotations().await?) {
                printed += 1;
                console.line(match self.json {
                    true => serde_json::to_string(&annotation)?,
                    false => annotation.markdown(printed),
                });
            }
            laravel::task::select! {
                _ = laravel::task::sleep(Duration::from_secs(self.interval)) => {}
                _ = shutdown.wait() => return Ok(0),
            }
        }
    }
}

/// Print a skill file that teaches an AI agent how to use the debugbar.
#[derive(clap::Parser)]
#[command(name = "debugbar:skills")]
pub struct Skills;

#[laravel::console::command]
impl Skills {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line(SKILL.trim_end());

        Ok(())
    }
}

fn store_of<'a>(console: &mut Console, history: &'a History) -> Option<&'a dyn AnnotationStore> {
    let store = history.annotations();
    if store.is_none() {
        console.error("The configured storage does not keep annotations.");
    }
    store
}
