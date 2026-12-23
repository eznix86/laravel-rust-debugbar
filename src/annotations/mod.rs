mod commands;
mod routes;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::history::{ActivityKind, RequestRecord, now_ms};

pub use commands::{Annotations, ResolveAnnotation, Skills, WatchAnnotations};
pub use routes::{destroy, index, store, update};

pub const SKILL: &str = include_str!("../../resources/SKILL.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, laravel::Enum)]
#[serde(rename_all = "lowercase")]
pub enum AnnotationStatus {
    Pending,
    Resolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub status: AnnotationStatus,
    pub created_ms: u64,
    pub resolved_ms: Option<u64>,
    pub note: String,
    pub url: String,
    pub path: String,
    pub selector: String,
    pub element: Element,
    pub request_id: Option<u64>,
    pub request: Option<String>,
    pub view_file: Option<String>,
    pub page_file: Option<String>,
    pub component: Option<Component>,
}

#[laravel::input]
#[derive(Debug, Clone, Default, Serialize)]
pub struct Element {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub text: String,
    pub id: Option<String>,
    #[serde(default)]
    pub classes: Vec<String>,
}

#[laravel::input]
#[derive(Debug, Clone, Serialize)]
pub struct Component {
    #[serde(default)]
    pub framework: String,
    #[serde(default)]
    pub name: String,
    pub file: Option<String>,
}

#[async_trait::async_trait]
pub trait AnnotationStore: Send + Sync {
    async fn annotations(&self) -> io::Result<Vec<Annotation>>;

    async fn save_annotation(&self, annotation: &Annotation) -> io::Result<()>;

    async fn delete_annotation(&self, id: u64) -> io::Result<bool>;

    async fn annotation(&self, id: u64) -> io::Result<Option<Annotation>> {
        Ok(self
            .annotations()
            .await?
            .into_iter()
            .find(|annotation| annotation.id == id))
    }
}

impl Annotation {
    pub fn is_pending(&self) -> bool {
        self.status == AnnotationStatus::Pending
    }

    pub fn set_status(&mut self, status: AnnotationStatus) {
        self.status = status;
        self.resolved_ms = (status == AnnotationStatus::Resolved).then(now_ms);
    }

    pub(crate) fn link_record(&mut self, record: &RequestRecord) {
        self.request = Some(format!("{} {}", record.method, record.uri));
        self.page_file = record.inertia_page_file.clone();
        self.view_file = record
            .activity
            .iter()
            .filter(|activity| activity.kind == ActivityKind::Views)
            .find_map(|activity| {
                activity
                    .fields
                    .iter()
                    .find(|(name, _)| name == "file")
                    .map(|(_, file)| file.clone())
            });
    }

    pub fn markdown(&self, number: usize) -> String {
        let note = self.note.trim();
        let (heading, rest) = note.split_once('\n').unwrap_or((note, ""));
        let mut out = format!("## {number}. {}\n\n", heading.trim());
        if !rest.trim().is_empty() {
            let _ = write!(out, "{}\n\n", rest.trim());
        }
        for (label, value) in self.markdown_lines() {
            let _ = writeln!(out, "- {label}: {value}");
        }
        out
    }

    fn markdown_lines(&self) -> Vec<(&'static str, String)> {
        let mut lines = Vec::new();
        let page = match (&self.request, self.url.is_empty()) {
            (Some(request), false) => format!("{request} ({})", self.url),
            (Some(request), true) => request.clone(),
            (None, _) => self.url.clone(),
        };
        lines.push(("Page", page));
        if !self.element.tag.is_empty() {
            let text = &self.element.text;
            lines.push((
                "Element",
                match text.is_empty() {
                    true => format!("`{}`", self.element.tag),
                    false => format!("`{}` {text:?}", self.element.tag),
                },
            ));
        }
        lines.push(("Selector", format!("`{}`", self.selector)));
        if let Some(component) = self.component.as_ref().filter(|component| !component.name.is_empty()) {
            let mut text = component.name.clone();
            if !component.framework.is_empty() {
                let _ = write!(text, " ({})", component.framework);
            }
            if let Some(file) = &component.file {
                let _ = write!(text, ", {file}");
            }
            lines.push(("Component", text));
        }
        if let Some(file) = &self.page_file {
            lines.push(("Page file", file.clone()));
        }
        if let Some(file) = &self.view_file {
            lines.push(("View", file.clone()));
        }
        if let Some(id) = self.request_id {
            lines.push(("Debugbar record", format!("{id} (`debugbar:get {id}`)")));
        }
        lines.push((
            "Annotation",
            format!("{} (resolve with `debugbar:annotations:resolve {}`)", self.id, self.id),
        ));
        lines.retain(|(_, value)| !value.is_empty());
        lines
    }
}

pub fn markdown(annotations: &[Annotation]) -> String {
    annotations.iter().enumerate().fold(
        String::from("# Debugbar annotations\n"),
        |mut out, (index, annotation)| {
            out.push('\n');
            out.push_str(&annotation.markdown(index + 1));
            out
        },
    )
}

pub fn pending(annotations: Vec<Annotation>) -> Vec<Annotation> {
    annotations.into_iter().filter(Annotation::is_pending).collect()
}

#[derive(Default)]
pub struct Watcher {
    printed: HashSet<u64>,
}

impl Watcher {
    pub fn unseen(&mut self, annotations: Vec<Annotation>) -> Vec<Annotation> {
        annotations
            .into_iter()
            .filter(|annotation| match annotation.is_pending() {
                true => self.printed.insert(annotation.id),
                false => {
                    self.printed.remove(&annotation.id);
                    false
                }
            })
            .collect()
    }
}

pub(crate) fn relative_file(root: &Path, file: &str) -> String {
    let path = Path::new(file);
    if path.is_absolute()
        && let Ok(relative) = path.strip_prefix(root)
    {
        return relative.to_string_lossy().replace('\\', "/");
    }
    let without_query = file.split_once('?').map_or(file, |(path, _)| path);
    match without_query.strip_prefix('/') {
        Some(trimmed) if root.join(trimmed).exists() => trimmed.to_owned(),
        _ => file.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn annotation(id: u64, status: AnnotationStatus) -> Annotation {
        Annotation {
            id,
            status,
            created_ms: 0,
            resolved_ms: None,
            note: "Make it blue\nAnd bigger".to_owned(),
            url: "http://localhost:8000/users?page=2".to_owned(),
            path: "/users".to_owned(),
            selector: "main > button".to_owned(),
            element: Element {
                tag: "button".to_owned(),
                text: "Save".to_owned(),
                ..Element::default()
            },
            request_id: None,
            request: None,
            view_file: None,
            page_file: None,
            component: None,
        }
    }

    #[test]
    fn a_watched_annotation_is_printed_once_until_it_is_reopened() {
        let mut watcher = Watcher::default();
        let first = vec![
            annotation(1, AnnotationStatus::Pending),
            annotation(2, AnnotationStatus::Resolved),
        ];

        let ids = |found: Vec<Annotation>| found.iter().map(|annotation| annotation.id).collect::<Vec<_>>();
        assert_eq!(ids(watcher.unseen(first.clone())), [1]);
        assert!(watcher.unseen(first).is_empty());
        watcher.unseen(vec![annotation(1, AnnotationStatus::Resolved)]);
        assert_eq!(ids(watcher.unseen(vec![annotation(1, AnnotationStatus::Pending)])), [1]);
    }

    #[test]
    fn the_first_line_of_the_note_is_the_heading_and_the_rest_its_body() {
        assert_eq!(
            annotation(7, AnnotationStatus::Pending).markdown(1),
            "## 1. Make it blue\n\nAnd bigger\n\n\
             - Page: http://localhost:8000/users?page=2\n\
             - Element: `button` \"Save\"\n\
             - Selector: `main > button`\n\
             - Annotation: 7 (resolve with `debugbar:annotations:resolve 7`)\n"
        );
    }

    #[test]
    fn a_linked_record_gives_its_request_page_file_and_first_view() {
        use crate::history::{Activity, RecordKind};

        let mut record = RequestRecord::new(9, RecordKind::Request, "GET", "/users");
        record.inertia_page_file = Some("resources/js/pages/Users/Index.tsx".to_owned());
        record.activity = ["resources/views/app.html", "resources/views/other.html"]
            .into_iter()
            .map(|file| Activity {
                kind: ActivityKind::Views,
                message: "View rendered".to_owned(),
                fields: vec![("file".to_owned(), file.to_owned())],
                at_ms: 0.0,
                duration_ms: None,
                code: None,
                trace: Vec::new(),
                value: None,
            })
            .collect();
        let mut linked = annotation(1, AnnotationStatus::Pending);

        linked.link_record(&record);

        assert_eq!(linked.request.as_deref(), Some("GET /users"));
        assert_eq!(linked.page_file.as_deref(), Some("resources/js/pages/Users/Index.tsx"));
        assert_eq!(linked.view_file.as_deref(), Some("resources/views/app.html"));
    }

    #[test]
    fn a_component_file_becomes_relative_to_the_app_root() {
        let root = std::env::temp_dir().join(format!("debugbar-relative-{}", std::process::id()));
        std::fs::create_dir_all(root.join("resources/js")).unwrap();
        std::fs::write(root.join("resources/js/Card.vue"), "").unwrap();
        let absolute = root.join("resources/js/Card.vue").display().to_string();

        for (file, expected) in [
            (absolute.as_str(), "resources/js/Card.vue"),
            ("/resources/js/Card.vue?t=17", "resources/js/Card.vue"),
            ("/resources/js/Missing.vue", "/resources/js/Missing.vue"),
            ("/somewhere/else/Card.vue", "/somewhere/else/Card.vue"),
            ("resources/js/Card.vue", "resources/js/Card.vue"),
        ] {
            assert_eq!(relative_file(&root, file), expected, "{file}");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
