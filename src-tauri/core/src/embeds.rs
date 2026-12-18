//! Video embeds: a figure that shows its poster and, on a click, a
//! provider's player in a frame the reader page makes itself. The providers
//! are a fixed list; an author gives only a checked video id.

/// A provider a figure may embed, named by its runtime ref
/// (`\interactiveruntime[runtime=youtube@1]{<id>}`).
pub struct Provider {
    /// The ref the macro names.
    pub reference: &'static str,
    /// The origin the reader frames and its `frame-src` names.
    pub origin: &'static str,
    id_ok: fn(&str) -> bool,
    path: &'static str,
    query: &'static str,
}

impl Provider {
    /// Whether `id` is a video id this provider issues.
    pub fn valid_id(&self, id: &str) -> bool {
        (self.id_ok)(id)
    }

    /// The player's address for a checked id; it plays as it loads.
    pub fn player(&self, id: &str) -> String {
        format!("{}{}{id}?{}", self.origin, self.path, self.query)
    }
}

fn youtube_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn vimeo_id(id: &str) -> bool {
    (1..=12).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_digit())
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        reference: "youtube@1",
        origin: "https://www.youtube-nocookie.com",
        id_ok: youtube_id,
        path: "/embed/",
        query: "autoplay=1&rel=0",
    },
    Provider {
        reference: "vimeo@1",
        origin: "https://player.vimeo.com",
        id_ok: vimeo_id,
        path: "/video/",
        query: "autoplay=1&dnt=1",
    },
];

/// The provider a runtime ref names.
pub fn by_ref(reference: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.reference == reference)
}

/// Whether a runtime name (no major) is a provider's.
pub fn is_provider_name(name: &str) -> bool {
    PROVIDERS
        .iter()
        .any(|p| p.reference.split('@').next() == Some(name))
}

/// The option an embed records its video id under.
pub const VIDEO: &str = "video";
