use pdfcraft_engine::{
    Edit, FieldValue, Hidden, Markup, NewAnnotation, NoteIcon, OverlayLook, Shape, Style, rect_quad,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Action {
    Rotate {
        page_id: u64,
        degrees: i64,
    },
    RemovePages {
        page_ids: Vec<u64>,
    },
    Move {
        page_id: u64,
        index: usize,
    },
    Field {
        name: String,
        value: FormInput,
    },
    Annotate {
        page_id: u64,
        kind: Annotation,
        points: Vec<[f64; 2]>,
        #[serde(default)]
        text: String,
    },
    ApplyRedactions,
    Sanitize,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub(super) enum FormInput {
    Text(String),
    Check(bool),
    Radio(Option<String>),
    Choice(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Annotation {
    Highlight,
    Box,
    Ink,
    Note,
    Redact,
}

pub(super) fn translate(
    actions: Vec<Action>,
    pages: &mut Vec<u64>,
) -> Result<(Vec<Edit>, bool), String> {
    if actions.is_empty() || actions.len() > 1024 {
        return Err("A PDF edit requires between 1 and 1,024 actions".into());
    }
    let mut full_rewrite = false;
    let mut edits = Vec::with_capacity(actions.len());
    for action in actions {
        let edit = match action {
            Action::Rotate { page_id, degrees } => {
                if ![90, 180, 270, -90].contains(&degrees) {
                    return Err("Unsupported page rotation".into());
                }
                Edit::RotatePages {
                    pages: vec![page(pages, page_id)?],
                    degrees,
                }
            }
            Action::RemovePages { page_ids } => {
                let indices = page_indices(pages, &page_ids)?;
                if indices.len() == pages.len() {
                    return Err("Keep at least one page in the PDF".into());
                }
                let mut sorted = indices.clone();
                sorted.sort_unstable();
                for index in sorted.into_iter().rev() {
                    pages.remove(index);
                }
                full_rewrite = true;
                Edit::DeletePages { pages: indices }
            }
            Action::Move { page_id, index } => {
                if index >= pages.len() {
                    return Err("The page destination is out of range".into());
                }
                let current = page(pages, page_id)?;
                if current == index {
                    continue;
                }
                let to = if index > current { index + 1 } else { index };
                pages.remove(current);
                pages.insert(index, page_id);
                Edit::MovePages {
                    pages: vec![current],
                    to,
                }
            }
            Action::Field { name, value } => {
                if name.is_empty() || name.len() > 1024 {
                    return Err("Invalid form field name".into());
                }
                Edit::SetFieldValue {
                    name,
                    value: value.validate()?,
                }
            }
            Action::Annotate {
                page_id,
                kind,
                points,
                text,
            } => Edit::AddAnnotation(annotation(page(pages, page_id)?, kind, points, text)?),
            Action::ApplyRedactions => {
                full_rewrite = true;
                Edit::ApplyRedactions { pages: None }
            }
            Action::Sanitize => {
                full_rewrite = true;
                Edit::RemoveHidden {
                    which: vec![
                        Hidden::Metadata,
                        Hidden::Attachments,
                        Hidden::HiddenText,
                        Hidden::HiddenLayers,
                        Hidden::LinksActionsScripts,
                        Hidden::PrivateData,
                    ],
                }
            }
        };
        edits.push(edit);
    }
    Ok((edits, full_rewrite))
}

fn page(pages: &[u64], id: u64) -> Result<usize, String> {
    pages
        .iter()
        .position(|page| *page == id)
        .ok_or_else(|| "The selected PDF page is no longer present".into())
}

pub(super) fn page_indices(pages: &[u64], ids: &[u64]) -> Result<Vec<usize>, String> {
    use std::collections::HashSet;

    if ids.is_empty() || ids.len() > pages.len() {
        return Err("Invalid PDF page selection".into());
    }
    let mut seen = HashSet::with_capacity(ids.len());
    ids.iter()
        .map(|id| {
            if !seen.insert(*id) {
                return Err("A PDF page was selected more than once".into());
            }
            page(pages, *id)
        })
        .collect()
}

impl FormInput {
    fn validate(self) -> Result<FieldValue, String> {
        match self {
            Self::Text(value) if value.len() <= 32_768 => Ok(FieldValue::Text(value)),
            Self::Check(value) => Ok(FieldValue::Check(value)),
            Self::Radio(value) if value.as_ref().is_none_or(|text| text.len() <= 1024) => {
                Ok(FieldValue::Radio(value))
            }
            Self::Choice(value)
                if value.len() <= 256 && value.iter().all(|text| text.len() <= 1024) =>
            {
                Ok(FieldValue::Choice(value))
            }
            _ => Err("The form input exceeds its size limit".into()),
        }
    }
}

fn annotation(
    page: usize,
    kind: Annotation,
    points: Vec<[f64; 2]>,
    text: String,
) -> Result<NewAnnotation, String> {
    if points.is_empty()
        || points.len() > 512
        || points
            .iter()
            .flatten()
            .any(|value| !value.is_finite() || value.abs() > 1e6)
        || text.len() > 4096
    {
        return Err("The annotation coordinates or text exceeded their limit".into());
    }
    let [left, bottom, right, top] = bounds(&points);
    let rect = [left, bottom, right, top];
    if !matches!(kind, Annotation::Note | Annotation::Ink) && (left == right || bottom == top) {
        return Err("The annotation requires a nonempty area".into());
    }
    let mut style = Style::default();
    let shape = match kind {
        Annotation::Highlight => {
            style.opacity = 0.35;
            Shape::TextMarkup {
                kind: Markup::Highlight,
                quads: vec![rect_quad(rect)],
            }
        }
        Annotation::Box => Shape::Rectangle { rect },
        Annotation::Ink if points.len() > 1 => Shape::Ink {
            strokes: vec![points],
        },
        Annotation::Note if !text.trim().is_empty() => Shape::Note {
            at: points[0],
            icon: NoteIcon::Comment,
        },
        Annotation::Redact => Shape::Redact {
            quads: vec![rect_quad(rect)],
            overlay: String::new(),
            look: OverlayLook::default(),
        },
        _ => return Err("The PDF annotation is incomplete".into()),
    };
    Ok(NewAnnotation {
        page,
        shape,
        style,
        contents: text,
        author: String::new(),
    })
}

fn bounds(points: &[[f64; 2]]) -> [f64; 4] {
    let [x, y] = points[0];
    points
        .iter()
        .fold([x, y, x, y], |[left, bottom, right, top], [x, y]| {
            [left.min(*x), bottom.min(*y), right.max(*x), top.max(*y)]
        })
}
