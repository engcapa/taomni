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
        #[serde(default)]
        points: Vec<[f64; 2]>,
        #[serde(default)]
        quads: Vec<[f64; 8]>,
        #[serde(default)]
        color: Option<String>,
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
    Underline,
    Strikeout,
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
                quads,
                color,
                text,
            } => Edit::AddAnnotation(annotation(
                page(pages, page_id)?,
                kind,
                points,
                quads,
                color.as_deref(),
                text,
            )?),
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
    quads: Vec<[f64; 8]>,
    color: Option<&str>,
    text: String,
) -> Result<NewAnnotation, String> {
    if (points.is_empty() && quads.is_empty())
        || points.len() > 512
        || quads.len() > 128
        || points
            .iter()
            .flatten()
            .chain(quads.iter().flatten())
            .any(|value| !value.is_finite() || value.abs() > 1e6)
        || text.len() > 4096
    {
        return Err("The annotation coordinates or text exceeded their limit".into());
    }
    if !quads.is_empty() {
        if !points.is_empty() {
            return Err("Provide only text quadrilaterals for a text markup".into());
        }
        let (shape, style) = text_markup(kind, quads, color)?;
        return Ok(NewAnnotation {
            page,
            shape,
            style,
            contents: text,
            author: String::new(),
        });
    }
    if color.is_some() {
        return Err("A custom color requires selected text".into());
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

fn text_markup(
    kind: Annotation,
    quads: Vec<[f64; 8]>,
    color: Option<&str>,
) -> Result<(Shape, Style), String> {
    if quads.iter().any(|[x1, y1, x2, y2, x3, y3, _, _]| {
        ((x2 - x1) * (y3 - y1) - (y2 - y1) * (x3 - x1)).abs() < 1e-6
    }) {
        return Err("The text markup requires nonempty quadrilaterals".into());
    }
    let (kind, default_color, opacity) = match kind {
        Annotation::Highlight => (Markup::Highlight, "#FFE27A", 0.35),
        Annotation::Underline if color.is_none() => (Markup::Underline, "#0078D6", 1.0),
        Annotation::Strikeout if color.is_none() => (Markup::StrikeOut, "#E32121", 1.0),
        _ => return Err("Unsupported PDF text markup".into()),
    };
    let hex = color.unwrap_or(default_color);
    let encoded = hex
        .strip_prefix('#')
        .filter(|value| value.len() == 6)
        .and_then(|value| u32::from_str_radix(value, 16).ok())
        .ok_or("The PDF annotation color is invalid")?;
    let style = Style {
        color: [16, 8, 0].map(|shift| f64::from((encoded >> shift) & 255) / 255.0),
        opacity,
        ..Style::default()
    };
    Ok((Shape::TextMarkup { kind, quads }, style))
}

fn bounds(points: &[[f64; 2]]) -> [f64; 4] {
    let [x, y] = points[0];
    points
        .iter()
        .fold([x, y, x, y], |[left, bottom, right, top], [x, y]| {
            [left.min(*x), bottom.min(*y), right.max(*x), top.max(*y)]
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUAD: [f64; 8] = [20.0, 100.0, 60.0, 100.0, 20.0, 90.0, 60.0, 90.0];

    #[test]
    fn translates_pdf_text_markups_with_their_quads_and_color() {
        let (shape, style) =
            text_markup(Annotation::Highlight, vec![QUAD, QUAD], Some("#B9FBC0")).unwrap();
        assert!(
            matches!(shape, Shape::TextMarkup { kind: Markup::Highlight, quads } if quads == vec![QUAD, QUAD])
        );
        assert_eq!(style.color, [185.0 / 255.0, 251.0 / 255.0, 192.0 / 255.0]);
        assert_eq!(style.opacity, 0.35);
        for (annotation, expected) in [
            (Annotation::Underline, Markup::Underline),
            (Annotation::Strikeout, Markup::StrikeOut),
        ] {
            let (shape, style) = text_markup(annotation, vec![QUAD], None).unwrap();
            assert!(
                matches!(shape, Shape::TextMarkup { kind, quads } if kind == expected && quads == vec![QUAD])
            );
            assert_eq!(style.opacity, 1.0);
        }
    }

    #[test]
    fn rejects_invalid_text_markup_before_revising_the_document() {
        assert!(
            annotation(
                0,
                Annotation::Underline,
                vec![],
                vec![[12.0; 8]],
                None,
                String::new()
            )
            .is_err()
        );
        assert!(annotation(0, Annotation::Box, vec![], vec![QUAD], None, String::new()).is_err());
        assert!(
            annotation(
                0,
                Annotation::Highlight,
                vec![],
                vec![QUAD; 129],
                None,
                String::new()
            )
            .is_err()
        );
        assert!(text_markup(Annotation::Highlight, vec![QUAD], Some("#notrgb")).is_err());
    }
}
