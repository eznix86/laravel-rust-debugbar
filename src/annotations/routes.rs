use laravel::container::Inject;
use laravel::http::header;
use laravel::http::{Created, NoContent};
use laravel::prelude::*;
use laravel::validation::{Sometimes, ValidatesRequest};

use super::{Annotation, AnnotationStatus, AnnotationStore, Component, Element, markdown, pending, relative_file};
use crate::config::DebugbarConfig;
use crate::history::{History, now_ms};
use crate::middleware::mask_url;

#[laravel::query]
pub struct Format {
    pub format: Option<String>,
    pub id: Option<u64>,
}

#[laravel::input]
pub struct NewAnnotation {
    #[validate(required)]
    pub note: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub path: String,
    #[validate(required)]
    pub selector: String,
    #[serde(default)]
    pub element: Element,
    pub request_id: Option<u64>,
    pub component: Option<Component>,
}

#[laravel::input]
pub struct AnnotationChanges {
    #[validate(required)]
    pub note: Sometimes<String>,
    pub status: Sometimes<AnnotationStatus>,
}

impl ValidatesRequest for NewAnnotation {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        Ok(local(request))
    }
}

impl ValidatesRequest for AnnotationChanges {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        Ok(local(request))
    }
}

pub async fn index(
    Query(format): Query<Format>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<Response> {
    guard(local(&request))?;
    let annotations = store_of(&history)?.annotations().await?;
    if format.format.as_deref() != Some("markdown") {
        return Ok(Json(annotations).into_response());
    }

    let shown = match format.id {
        Some(id) => annotations
            .into_iter()
            .filter(|annotation| annotation.id == id)
            .collect(),
        None => pending(annotations),
    };

    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], markdown(&shown)).into_response())
}

pub async fn store(
    history: Inject<History>,
    Valid(input): Valid<NewAnnotation>,
) -> laravel::Result<Created<Annotation>> {
    let store = store_of(&history)?;
    let root = crate::root();
    let settings = laravel::config().section::<DebugbarConfig>().clone();
    let mut annotation = Annotation {
        id: history.next_id(),
        status: AnnotationStatus::Pending,
        created_ms: now_ms(),
        resolved_ms: None,
        note: input.note.trim().to_owned(),
        url: mask_url(&input.url, &settings),
        path: input.path,
        selector: input.selector.trim().to_owned(),
        element: input.element,
        request_id: input.request_id.filter(|id| *id != 0),
        request: None,
        view_file: None,
        page_file: None,
        component: input.component.map(|component| Component {
            file: component.file.map(|file| relative_file(&root, &file)),
            ..component
        }),
    };
    if let Some(id) = annotation.request_id
        && let Some(record) = history.find(id).await?
    {
        annotation.link_record(&record);
    }
    store.save_annotation(&annotation).await?;

    Ok(Created(annotation))
}

pub async fn update(
    Params(id): Params<u64>,
    history: Inject<History>,
    Valid(changes): Valid<AnnotationChanges>,
) -> laravel::Result<Json<Annotation>> {
    let store = store_of(&history)?;
    let mut annotation = store.annotation(id).await?.ok_or_else(|| laravel::abort(404))?;
    if let Some(note) = changes.note.present() {
        annotation.note = note.trim().to_owned();
    }
    if let Some(status) = changes.status.present() {
        annotation.set_status(*status);
    }
    store.save_annotation(&annotation).await?;

    Ok(Json(annotation))
}

pub async fn destroy(
    Params(id): Params<u64>,
    history: Inject<History>,
    request: Request,
) -> laravel::Result<NoContent> {
    guard(local(&request))?;
    match store_of(&history)?.delete_annotation(id).await? {
        true => Ok(NoContent),
        false => Err(laravel::abort(404)),
    }
}

fn store_of(history: &History) -> laravel::Result<&dyn AnnotationStore> {
    history.annotations().ok_or_else(|| laravel::abort(404))
}

fn local(request: &Request) -> bool {
    laravel::config()
        .section::<DebugbarConfig>()
        .allows_history_from(request.ip())
}

fn guard(allowed: bool) -> laravel::Result<()> {
    if allowed { Ok(()) } else { Err(laravel::abort(403)) }
}
