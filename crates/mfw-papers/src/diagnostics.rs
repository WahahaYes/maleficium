//! What a compile reports about the paper's widgets.

use crate::widgets::{LostPoster, Paper, PosterLoss, Widget};
use mfw_project::Project;
use mfw_structure::Severity;

/// What the export would refuse, or the compile warns of, about one widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetDiagnostic {
    pub widget: String,
    pub message: String,
    pub severity: Severity,
}

/// Why widget `w` shows a placeholder instead of a poster, if it does.
pub(crate) fn no_poster(w: &Widget) -> Option<String> {
    Some(match (&w.poster, &w.lost_poster) {
        (Some(_), _) => return None,
        (None, None) => "it has no poster=".to_string(),
        (None, Some(LostPoster { path, why })) => match why {
            PosterLoss::Missing => format!("poster= {path}: file not found"),
            PosterLoss::Format => format!("poster= {path}: not a PDF, PNG or JPEG"),
        },
    })
}

/// What the export would refuse about the compiled paper's widgets, as errors;
/// a widget without a poster to show, or without `alt=`, as a warning.
pub fn of(p: &Project, paper: &Paper) -> Vec<WidgetDiagnostic> {
    let warnings = paper.widgets.iter().flat_map(|w| {
        let poster = no_poster(w).map(|why| format!("widget {} shows a placeholder: {why}", w.id));
        let alt = format!("widget {} has no alt=: describe it in one line", w.id);
        let alt = w.alt.is_empty().then_some(alt);
        poster
            .into_iter()
            .chain(alt)
            .map(|message| WidgetDiagnostic {
                widget: w.id.clone(),
                message,
                severity: Severity::Warning,
            })
    });
    crate::bundle::check_compiled(p.root(), paper)
        .into_iter()
        .map(|(widget, message)| WidgetDiagnostic {
            widget,
            message,
            severity: Severity::Error,
        })
        .chain(warnings)
        .collect()
}
