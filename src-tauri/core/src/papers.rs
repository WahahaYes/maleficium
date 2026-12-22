//! What a compile reports about the paper's widgets.

use crate::Core;
use crate::widgets::{LostPoster, Paper, PosterLoss, Widget};
use maleficium_structure::Severity;
use typed_path::Utf8UnixPath;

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

/// What the export would refuse about the compiled paper's widgets (their
/// sources and options), as errors; a widget without a poster to show, as a
/// warning.
pub fn diagnostics(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    paper: &Paper,
) -> Vec<WidgetDiagnostic> {
    let warnings = paper.widgets.iter().filter_map(|w| {
        no_poster(w).map(|why| WidgetDiagnostic {
            widget: w.id.clone(),
            message: format!("widget {} shows a placeholder: {why}", w.id),
            severity: Severity::Warning,
        })
    });
    crate::bundle::check_compiled(cx, root_id, main_rel, paper)
        .into_iter()
        .map(|(widget, message)| WidgetDiagnostic {
            widget,
            message,
            severity: Severity::Error,
        })
        .chain(warnings)
        .collect()
}
