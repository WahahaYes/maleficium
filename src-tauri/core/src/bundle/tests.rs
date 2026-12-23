use super::*;
use base64::Engine;
use serde_json::Value;

/// A real compile of e2e/fixtures/interactive: pdf and sidecar.
const REAL_PDF: &[u8] = include_bytes!("../../testdata/interactive/main.pdf");
const REAL_SIDECAR: &str = include_str!("../../testdata/interactive/main.mfw");
/// A latexml-shaped conversion of the same fixture (see reflow/article).
const CONVERTED: &str = include_str!("../reflow/fixtures/interactive-converted.frag");

/// The real sidecar's widgets alone, for a test to add its own theme and reader
/// settings to.
fn recorded() -> String {
    REAL_SIDECAR
        .lines()
        .filter(|l| !l.starts_with("theme|") && !l.starts_with("reader|"))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The fixture's conversion without its deliberate problems: a missing
/// figure, an undefined macro and hostile markup.
fn clean_conversion() -> String {
    let start = CONVERTED.find("<figure id=\"S1.F4\"").unwrap();
    let end = CONVERTED[start..].find("</figure>").unwrap() + start + "</figure>".len();
    let mut html = format!("{}{}", &CONVERTED[..start], &CONVERTED[end..]);
    html = html.replace(
        "<span class=\"ltx_ERROR undefined\">\\undefinedmacro</span>",
        "",
    );
    let hostile = html.find("<p class=\"ltx_p\" onclick").unwrap();
    let hostile_end = html[hostile..].find("</p>").unwrap() + hostile + "</p>".len();
    html.replace_range(hostile..hostile_end, "");
    html
}

/// A converter that hands back fixed HTML, log errors and the log, or fails.
struct Fixed {
    html: Result<String, String>,
    errors: Vec<String>,
    log: String,
}

impl reflow::convert::Converter for Fixed {
    fn convert(
        &self,
        _cx: &Core,
        main: &Path,
        work: &Path,
        _cancel: &CancelToken,
    ) -> reflow::convert::Conversion {
        assert!(main.is_absolute() && main.is_file(), "{}", main.display());
        assert!(work.is_dir(), "an empty scratch folder");
        reflow::convert::Conversion {
            html: self.html.clone(),
            errors: self.errors.clone(),
            log: self.log.clone(),
        }
    }
}

fn converts_to(p: &Project, html: Result<String, String>, errors: &[&str]) {
    p.cx.set_converter(std::sync::Arc::new(Fixed {
        html,
        errors: errors.iter().map(|e| e.to_string()).collect(),
        log: String::new(),
    }));
}

struct Project {
    cx: Core,
    id: String,
    root: PathBuf,
    out: PathBuf,
}

/// The fixture project granted as a root on its own dirs, compiled (pdf and
/// sidecar in its outdir), plus an empty scratch folder outside it to
/// export into.
fn project(name: &str, sidecar: &str) -> Project {
    let dirs = crate::test_scratch::dir(&format!("bundle-{name}-dirs"));
    let _ = std::fs::remove_dir_all(&dirs);
    project_on(name, sidecar, crate::Dirs::under(&dirs))
}

/// [`project`] on the given dirs.
fn project_on(name: &str, sidecar: &str, dirs: crate::Dirs) -> Project {
    let cx = Core::with_dirs(dirs);
    let dir = crate::test_scratch::dir(&format!("bundle-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let root_dir = dir.join("proj");
    crate::test_scratch::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e/fixtures/interactive"),
        &root_dir,
    );
    let root = dunce::canonicalize(&root_dir).unwrap();
    let id = format!("bundle-{name}");
    crate::fs::grant_root(&cx, &id, &root.to_string_lossy()).unwrap();
    let o = crate::outputs::outputs_of(&cx, &id, main_tex()).unwrap();
    let _ = std::fs::remove_dir_all(&o.outdir);
    std::fs::create_dir_all(&o.outdir).unwrap();
    std::fs::write(o.outdir.join(&o.pdf_name), REAL_PDF).unwrap();
    std::fs::write(o.outdir.join("main.mfw"), sidecar).unwrap();
    let out = dunce::canonicalize({
        std::fs::create_dir_all(dir.join("out")).unwrap();
        dir.join("out")
    })
    .unwrap();
    let p = Project { cx, id, root, out };
    converts_to(&p, Ok(clean_conversion()), &[]);
    p
}

fn export(p: &Project, dest: &str, profile: BundleProfile) -> Result<BundleExported, String> {
    export_bundle(&p.cx, &p.id, main_tex(), dest, profile, &CancelToken::new())
}

fn main_tex() -> &'static Utf8UnixPath {
    Utf8UnixPath::new("main.tex")
}

fn dest(p: &Project, name: &str) -> String {
    p.out.join(name).to_string_lossy().to_string()
}

fn manifest_of(folder: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).unwrap()).unwrap()
}

fn files_under(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                walk(base, &e.path(), out);
            } else {
                out.push(crate::fs::rel_to(base, &e.path()).unwrap().into_string());
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, dir, &mut v);
    v.sort();
    v
}

fn island_json(html: &str, id: &str) -> Value {
    let open = format!("<script type=\"application/json\" id=\"{id}\">");
    let s = html.find(&open).unwrap() + open.len();
    let e = html[s..].find("</script>").unwrap() + s;
    serde_json::from_str(&html[s..e]).unwrap()
}

/// The export's placeholder-poster warnings.
fn placeholders(e: &BundleExported) -> Vec<&str> {
    e.warnings
        .iter()
        .filter(|w| w.kind == BundleWarningKind::PlaceholderPoster)
        .map(|w| w.message.as_str())
        .collect()
}

fn kinds(e: &BundleExported) -> Vec<BundleWarningKind> {
    e.warnings.iter().map(|w| w.kind).collect()
}

#[test]
fn the_folder_profile_writes_the_layout_and_the_manifest_validates() {
    let p = project("folder", &recorded());
    let d = dest(&p, "paper");
    let r = export(&p, &d, BundleProfile::Folder).unwrap();
    let folder = PathBuf::from(&d);
    assert_eq!((r.widgets, r.profile), (4, BundleProfile::Folder));

    let m = manifest_of(&folder);
    read_back(&m).unwrap();
    assert_eq!(m["format"], "maleficium-paper-bundle");
    assert_eq!(m["profile"], "folder");
    assert_eq!(m["pdf"]["path"], "paper.pdf");
    assert_eq!(
        std::fs::read(folder.join("paper.pdf")).unwrap(),
        REAL_PDF,
        "paper.pdf is the compiled pdf, byte for byte"
    );
    assert_eq!(m["pdf"]["sha256"], sha_of(REAL_PDF));
    assert!(m["pdf"]["pages"].as_u64().unwrap() >= 3);

    let ids: Vec<&str> = m["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["fig-above", "fig-below", "fig-no-alt", "fig-demo"]);
    // One page for each folder, whatever the number of figures naming it, and
    // the posters beside the page like any figure.
    let files = files_under(&folder);
    let (figures, rest): (Vec<_>, Vec<_>) = files.iter().partition(|f| f.starts_with("figures/"));
    assert_eq!(figures.len(), 2, "{figures:?}");
    assert_eq!(
        rest,
        [
            "index.html",
            "manifest.json",
            "paper.pdf",
            "theme/theme.css",
            "theme/theme.json",
            "widgets/demo/index.html",
            "widgets/shared sheet/index.html",
        ]
    );
    let index = reader_html(&d, BundleProfile::Folder);
    let poster = |id: &str| {
        let fig = &index[index.find(&format!("data-widget=\"{id}\"")).unwrap()..];
        fig.split("<img class=\"poster\" src=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap()
            .to_string()
    };
    let src = poster("fig-above");
    assert!(src.starts_with("figures/"), "{src}");
    assert_eq!(
        std::fs::read(folder.join(src)).unwrap(),
        std::fs::read(p.root.join("figures/demo.png")).unwrap()
    );
    assert_eq!(
        placeholders(&r),
        ["widget fig-demo shows a placeholder: it has no poster="]
    );
    assert_eq!(m["formatVersion"], 2);
    let digest = source_digest(&p.root, main_tex(), BundleProfile::Folder).unwrap();
    assert_eq!(m["source"], json!({ "digest": digest }));

    // Nothing was written into the project, and no staging folder is left.
    assert!(!files_under(&p.root).iter().any(|f| f.contains("manifest")));
    let left: Vec<_> = std::fs::read_dir(&p.out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(left, ["paper"]);

    // A poster= file deleted since the compile: the export still goes
    // through, its widget showing a placeholder, with a warning.
    std::fs::remove_file(p.root.join("figures/demo.png")).unwrap();
    let d = dest(&p, "gone");
    let r = export(&p, &d, BundleProfile::Folder).unwrap();
    assert_eq!(
        placeholders(&r),
        [
            "widget fig-above shows a placeholder: poster= figures/demo.png: file not found",
            "widget fig-demo shows a placeholder: it has no poster="
        ]
    );
}

/// The same paper in a folder of its own, reaching its files through `..`,
/// exports what it exports from the root.
#[test]
fn a_paper_in_a_folder_takes_its_files_from_the_whole_project() {
    let p = project("in-a-folder", &recorded());
    let at_root = export(&p, &dest(&p, "root"), BundleProfile::Folder).unwrap();

    let main = Utf8UnixPath::new("paper/main.tex");
    std::fs::create_dir(p.root.join("paper")).unwrap();
    std::fs::copy(p.root.join("main.tex"), p.root.join("paper/main.tex")).unwrap();
    let up = |text: &str| {
        ["figures/", "widgets/"]
            .iter()
            .fold(text.to_string(), |t, dir| {
                t.replace(dir, &format!("../{dir}"))
            })
    };
    let o = crate::outputs::outputs_of(&p.cx, &p.id, main).unwrap();
    std::fs::create_dir_all(&o.outdir).unwrap();
    std::fs::write(o.outdir.join("main.pdf"), REAL_PDF).unwrap();
    std::fs::write(o.outdir.join("main.mfw"), up(&recorded())).unwrap();
    converts_to(&p, Ok(up(&clean_conversion())), &[]);
    let d = dest(&p, "folder");
    let r = export_bundle(
        &p.cx,
        &p.id,
        main,
        &d,
        BundleProfile::Folder,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(r.warnings, at_root.warnings);
    let files = |d: &str| files_under(&Path::new(d).join("figures"));
    assert_eq!(files(&d), files(&dest(&p, "root")));
}

/// A paper of folder widgets, one per `(id, folder, options)`, each ending on
/// its own line of main.tex, 11 the first.
fn folders(name: &str, widgets: &[(&str, &str, &str)]) -> Project {
    let mut sidecar = String::from("mfw 2\n");
    let mut html = String::new();
    for (i, (id, folder, options)) in widgets.iter().enumerate() {
        let options = match *options {
            "" => String::new(),
            o => format!(",options={o}"),
        };
        sidecar.push_str(&format!(
            "widget|{id}|{folder}|||house|figures/demo.png|height=60pt{options}|A demo\nsize|{id}|80pt|60pt|345pt\nat|{id}|{}|\n",
            i + 11
        ));
        html.push_str("<p class=\"ltx_p\"><span class=\"ltx_text m-widget\"></span></p>");
    }
    let p = project(name, &sidecar);
    let article = clean_conversion();
    let at = article.find("<article").unwrap();
    let start = at + article[at..].find('>').unwrap() + 1;
    let end = article.find("</article>").unwrap();
    converts_to(
        &p,
        Ok(format!("{}{html}{}", &article[..start], &article[end..])),
        &[],
    );
    p
}

fn write(p: &Project, rel: &str, bytes: &[u8]) {
    let at = p.root.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, bytes).unwrap();
}

/// A link to the folder `to`, at `at` in the project.
fn link(p: &Project, to: &Path, at: &str) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, p.root.join(at)).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(to, p.root.join(at)).unwrap();
}

#[test]
fn figures_naming_one_folder_share_its_page_and_keep_their_options() {
    let p = folders(
        "shared-folder",
        &[
            ("one", "widgets/two words/", "sheet=goap"),
            ("two", "widgets/x/.././two words", "label=a%20%26%20b"),
        ],
    );
    let page = "<link rel=\"stylesheet\" href=\"look/style.css\"><img src=\"../../figures/demo.png\"><img src=\"gone.png\"><script src=\"app.js\"></script>";
    let page = format!(
        "{page}<img src=\"%2Eenv\"><link rel=\"data\" href=\"data/config\"><link rel=\"data\" href=\"out/run.log\">"
    );
    write(&p, "widgets/two words/index.html", page.as_bytes());
    write(
        &p,
        "widgets/two words/look/style.css",
        b"@font-face{src:url(face.ttf)}",
    );
    for f in [
        "look/face.ttf",
        "look/OFL.txt",
        "app.js",
        "rows.csv",
        "README.md",
        "out/run.log",
    ] {
        write(&p, &format!("widgets/two words/{f}"), b"x");
    }
    // A hidden file, by its own name and through a link.
    write(&p, "widgets/two words/.env", b"KEY");
    write(&p, ".git/config", b"KEY");
    link(&p, &p.root.join(".git"), "widgets/two words/data");
    for (name, profile) in [
        ("folder", BundleProfile::Folder),
        ("single.html", BundleProfile::SingleFile),
    ] {
        let d = dest(&p, name);
        let r = export(&p, &d, profile).unwrap();
        let told: Vec<_> = r
            .warnings
            .iter()
            .filter(|w| w.kind == BundleWarningKind::UnfoldedFiles)
            .map(|w| w.message.as_str())
            .collect();
        assert_eq!(
            told,
            [
                "widgets/two words names files that are not in the project, so they do not load: gone.png",
                "widgets/two words names hidden files (a name in the path, or in what it links to, starts with a dot), so they do not load. Rename one only if it may be published: %2Eenv, data/config",
                "widgets/two words has files the export did not carry into its page, so a script, link or frame that asks for them will not find them: rows.csv",
            ],
            "{name}: once for the folder"
        );
        let index = reader_html(&d, profile);
        for (id, options) in [("one", "sheet=goap"), ("two", "label=a%20%26%20b")] {
            assert!(index.contains(&format!(
                "data-widget=\"{id}\" data-folder=\"widgets/two words\" data-options=\"{options}\""
            )));
        }
        let doc = if profile == BundleProfile::Folder {
            let pages = files_under(&Path::new(&d).join("widgets"));
            assert_eq!(pages, ["two words/index.html"], "the page and nothing else");
            std::fs::read_to_string(Path::new(&d).join("widgets/two words/index.html")).unwrap()
        } else {
            let docs = island_json(&index, "mfw-widgets");
            assert_eq!(docs.as_object().unwrap().len(), 1);
            docs["widgets/two words/index.html"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert!(doc.starts_with(&fold::widget_document("")));
        assert!(!doc.contains("http-equiv"), "{name}: no policy of its own");
        for held in [
            "src:url(\"data:font/ttf",
            "src=\"data:image/png",
            "<script>x</script>",
            "href=\"data:application/octet-stream;base64,eA==\"",
        ] {
            assert!(doc.contains(held), "{name}: {held}");
        }
        assert!(!doc.contains("S0VZ"), "{name}: a hidden file's bytes");
    }
}

#[test]
fn a_folder_without_a_page_of_the_project_is_an_error_on_its_line_until_fixed() {
    let p = folders(
        "bad-folder",
        &[
            ("missing", "widgets/missing/", ""),
            ("no-page", "figures", ""),
            ("root", "widgets/..", ""),
            ("outside", "../out/w", ""),
            ("gone-outside", "../nowhere", ""),
            ("linked-out", "widgets/linked", ""),
            ("good", "widgets/alias", ""),
            ("colon", "widgets/c:d", ""),
            ("backslash", "widgets\\demo", ""),
            ("hidden", ".cache/w", ""),
            ("linked-hidden", "widgets/kept", ""),
        ],
    );
    write(&p, "index.html", b"<p>the project's own");
    std::fs::create_dir_all(p.out.join("w")).unwrap();
    std::fs::write(p.out.join("w/index.html"), "<p>outside").unwrap();
    link(&p, &p.out.join("w"), "widgets/linked");
    link(&p, &p.root.join("widgets/demo"), "widgets/alias");
    write(&p, ".cache/w/index.html", b"<p>");
    link(&p, &p.root.join(".cache/w"), "widgets/kept");
    let o = crate::outputs::outputs_of(&p.cx, &p.id, main_tex()).unwrap();
    std::fs::write(crate::log_file(&o.outdir, &o.main_file), "").unwrap();
    let said = || {
        crate::structure::diagnostics(&p.cx, &p.id, main_tex(), 50)
            .unwrap()
            .diagnostics
            .into_iter()
            .map(|d| format!("{}: {}", d.line, d.message))
            .collect::<Vec<_>>()
    };
    let root = "the project's own folder cannot be a widget: give its page a folder of its own";
    assert_eq!(
        said(),
        [
            "11: widget missing: there is no widgets/missing/index.html in the project",
            "12: widget no-page: there is no figures/index.html in the project",
            &format!("13: widget root: {root}"),
            "14: widget outside: ../out/w is outside the project",
            "15: widget gone-outside: ../nowhere is outside the project",
            "16: widget linked-out: widgets/linked is outside the project",
            "18: widget colon: widgets/c:d has a \\ or a : in its path: rename it",
            "19: widget backslash: widgets\\demo has a \\ or a : in its path: rename it",
            "20: widget hidden: .cache/w/index.html is a hidden file (a name in its path, or in what it links to, starts with a dot): rename or move the folder",
            "21: widget linked-hidden: widgets/kept/index.html is a hidden file (a name in its path, or in what it links to, starts with a dot): rename or move the folder",
        ]
    );
    // The export refuses the first in the same words.
    let d = dest(&p, "paper");
    let e = export(&p, &d, BundleProfile::Folder).unwrap_err();
    assert_eq!(
        e,
        "widget missing: there is no widgets/missing/index.html in the project"
    );
    assert!(!Path::new(&d).exists());

    write(&p, "widgets/missing/index.html", b"<p>");
    write(&p, "figures/index.html", b"<p>");
    // Windows removes a link to a folder as a folder.
    let linked = p.root.join("widgets/linked");
    std::fs::remove_file(&linked)
        .or_else(|_| std::fs::remove_dir(&linked))
        .unwrap();
    write(&p, "widgets/linked/index.html", b"<p>");
    assert_eq!(said().len(), 7, "a fixed folder's error goes");
}

#[test]
fn a_folder_with_the_path_of_another_file_of_the_export_is_refused() {
    for (i, folder) in ["index.html", "paper.pdf", "manifest.json/w"]
        .iter()
        .enumerate()
    {
        let p = folders(&format!("clash-{i}"), &[("one", folder, "")]);
        write(&p, &format!("{folder}/index.html"), b"<p>");
        let d = dest(&p, "paper");
        let e = export(&p, &d, BundleProfile::Folder).unwrap_err();
        assert!(e.contains("the export has two files at"), "{folder}: {e}");
        assert!(!Path::new(&d).exists());
        // A single file has no paths to clash.
        export(&p, &dest(&p, "one.html"), BundleProfile::SingleFile).unwrap();
    }
    // Beside the export's own folders is fine.
    let p = folders("beside", &[("one", "figures/w", "")]);
    write(&p, "figures/w/index.html", b"<p>");
    export(&p, &dest(&p, "paper"), BundleProfile::Folder).unwrap();
}

#[test]
fn the_single_file_profile_is_one_file_with_everything_inline() {
    let p = project("single", &format!("{}reader|pdflink|top\n", recorded()));
    let d = dest(&p, "paper.html");
    let r = export(&p, &d, BundleProfile::SingleFile).unwrap();
    assert!(PathBuf::from(&d).is_file());
    let left: Vec<_> = std::fs::read_dir(&p.out).unwrap().flatten().collect();
    assert_eq!(left.len(), 1, "one file and no staging remnant");
    let html = std::fs::read_to_string(&d).unwrap();
    assert_eq!(r.bytes, html.len() as u64);

    let m = island_json(&html, "mfw-manifest");
    read_back(&m).unwrap();
    assert_eq!(m["profile"], "single-file");
    assert!(m["pdf"]["path"].is_null());
    let href = html
        .split("id=\"pdf-link\" href=\"data:application/pdf;base64,")
        .nth(1)
        .and_then(|t| t.split('"').next())
        .unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(href)
            .unwrap(),
        REAL_PDF,
        "one copy, in the link"
    );
    assert!(!html.contains("mfw-pdf"));
    let widgets = island_json(&html, "mfw-widgets");
    assert_eq!(widgets.as_object().unwrap().len(), 2);
    assert!(
        widgets["widgets/demo/index.html"]
            .as_str()
            .unwrap()
            .contains("demo widget")
    );
    // No theme record: the house theme.
    let house = crate::theme::Theme::house();
    assert!(html.contains(&house.css().unwrap()));
    assert_eq!(island_json(&html, "mfw-theme"), house.json());
    let digest = source_digest(&p.root, main_tex(), BundleProfile::SingleFile).unwrap();
    assert_eq!(m["source"], json!({ "digest": digest }));
    // Islands: manifest, widgets, theme; then the script. A document string never
    // closes its island.
    assert_eq!(html.matches("</script>").count(), 4);
}

#[test]
fn a_destination_inside_the_project_is_refused_and_nothing_is_written() {
    let p = project("inside", &recorded());
    let before = files_under(&p.root);
    for (name, d) in [
        (
            "inside",
            p.root.join("export").to_string_lossy().to_string(),
        ),
        ("root itself", p.root.to_string_lossy().to_string()),
        (
            "a nested file",
            p.root
                .join("figures/out.html")
                .to_string_lossy()
                .to_string(),
        ),
    ] {
        for profile in [BundleProfile::Folder, BundleProfile::SingleFile] {
            let e = export(&p, &d, profile).unwrap_err();
            assert!(e.contains("inside the project"), "{name}/{profile:?}: {e}");
        }
    }
    // A folder that holds the project is just as wrong.
    let parent = p.root.parent().unwrap().to_string_lossy().to_string();
    assert!(export(&p, &parent, BundleProfile::Folder).is_err());
    assert_eq!(files_under(&p.root), before);
    assert!(!p.root.join("export").exists());
    // Relative destinations never validate.
    assert!(
        export(&p, "out/paper", BundleProfile::Folder)
            .unwrap_err()
            .contains("absolute")
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_that_leaves_the_project_is_not_followed() {
    let p = folders("symlink", &[("one", "widgets/peek", "")]);
    let outside = p.out.join("secret.txt");
    std::fs::write(&outside, b"KEY").unwrap();
    write(&p, "widgets/peek/index.html", b"<img src=\"link.png\">");
    std::os::unix::fs::symlink(&outside, p.root.join("widgets/peek/link.png")).unwrap();
    let d = dest(&p, "one.html");
    let r = export(&p, &d, BundleProfile::SingleFile).unwrap();
    assert!(
        r.warnings
            .iter()
            .any(|w| w.message.contains("not in the project") && w.message.ends_with("link.png")),
        "{:?}",
        r.warnings
    );
    let html = reader_html(&d, BundleProfile::SingleFile);
    assert!(!html.contains("S0VZ"), "the outside file's bytes");
}

#[test]
fn an_authors_text_reaches_the_page_as_data_and_never_as_markup() {
    let hostile = "</script><img src=x onerror=alert(1)>";
    let sidecar = recorded().replace("Live demo widget", hostile);
    let p = project("hostile-alt", &sidecar);
    let d = dest(&p, "paper.html");
    export(&p, &d, BundleProfile::SingleFile).unwrap();
    let html = reader_html(&d, BundleProfile::SingleFile);
    assert!(!html.contains("<img src=x"), "it never lands as markup");
    let label = format!("aria-label=\"{}\"", fold::attr(hostile));
    assert!(html.contains(&label));

    // A folder's name and the options, from a sidecar the package did not
    // write: they stay in their attributes, and in the island.
    let name = "widgets/a\"><meta name='generator' content='x'>";
    let options = "x=\"><figure data-widget='two' data-folder='w'>";
    let p = folders("hostile-folder", &[("one", name, options)]);
    write(&p, &format!("{name}/index.html"), b"<p>");
    for (d, profile) in [
        (dest(&p, "folder"), BundleProfile::Folder),
        (dest(&p, "one.html"), BundleProfile::SingleFile),
    ] {
        export(&p, &d, profile).unwrap();
        let doc = dom_query::Document::from(reader_html(&d, profile));
        assert_eq!(doc.select("meta[name=generator]").length(), 1);
        let figure = doc.select("[data-widget], [data-folder]");
        assert_eq!(figure.length(), 1);
        assert_eq!(figure.attr("data-folder").as_deref(), Some(name));
        assert_eq!(figure.attr("data-options").as_deref(), Some(options));
    }
}

#[test]
fn a_failed_export_leaves_nothing_at_the_destination() {
    let p = project("fail", &recorded());
    std::fs::remove_file(p.root.join("widgets/demo/index.html")).unwrap();
    let d = dest(&p, "paper");
    let e = export(&p, &d, BundleProfile::Folder).unwrap_err();
    assert!(e.contains("fig-demo"), "{e}");
    assert!(
        std::fs::read_dir(&p.out).unwrap().next().is_none(),
        "no folder, no staging remnant"
    );
}

#[test]
fn an_export_replaces_an_earlier_bundle_but_never_a_foreign_folder() {
    let p = project("replace", &recorded());
    let d = dest(&p, "paper");
    export(&p, &d, BundleProfile::Folder).unwrap();
    std::fs::write(PathBuf::from(&d).join("stale.txt"), "old").unwrap();
    export(&p, &d, BundleProfile::Folder).unwrap();
    assert!(
        !PathBuf::from(&d).join("stale.txt").exists(),
        "the earlier bundle was replaced whole"
    );

    let foreign = p.out.join("notes");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("mine.txt"), "keep").unwrap();
    let ours = "<meta name=\"generator\" content=\"Maleficium 1.0.0\">";
    let far = format!("<title>{}</title>{ours}", "x".repeat(1 << 17));
    let refused = |what: &str| {
        let before = files_under(&foreign);
        let e = export(&p, &foreign.to_string_lossy(), BundleProfile::Folder).unwrap_err();
        assert!(
            e.contains("not empty") && e.contains("older version, delete it first"),
            "{what}: {e}"
        );
        assert_eq!(files_under(&foreign), before, "{what}");
    };
    refused("no page");
    // An export of an older version.
    let old = foreign.join("manifest.json");
    std::fs::write(&old, "{\"format\":\"maleficium-paper-bundle\"}").unwrap();
    refused("a manifest and no page");
    let page = foreign.join("index.html");
    for html in [
        "",
        "<title>Mine</title>",
        "<meta name=generator content=\"Hugo 0.1\">",
        "<meta name=generator content=\"Not Maleficium 1.0.0\">",
        "<meta name=generator content=\"Maleficiumish 1.0.0\">",
        "<meta name=generator>",
        "<meta name=description content=\"Maleficium 1.0.0\">",
        &format!("<meta name=Generator content=Hugo>{ours}"),
        &format!("<!-- {ours} --><title>Mine</title>"),
        &format!("<title>{ours}</title>"),
        &format!("<script>'{ours}'</script>"),
        &format!("<style>{ours}</style>"),
        &format!("<noscript>{ours}</noscript>"),
        &format!("<template>{ours}</template>"),
        &format!("<html data-x='{ours}'><title>Mine</title>"),
        &format!("<body>{ours}"),
        &format!("<p>Mine</p>{ours}"),
        &format!("<svg>{ours}</svg>"),
        &far,
    ] {
        std::fs::write(&page, html).unwrap();
        refused(html.get(..120).unwrap_or(html));
        assert_eq!(std::fs::read_to_string(&page).unwrap(), html);
    }
    std::fs::write(&page, b"\xff\xfe\0\0").unwrap();
    refused("not text");
    std::fs::remove_file(&page).unwrap();
    std::fs::create_dir(&page).unwrap();
    std::fs::write(page.join("mine.txt"), "keep").unwrap();
    refused("a folder for a page");
    std::fs::remove_dir_all(&page).unwrap();
    #[cfg(unix)]
    {
        // A link to an export, for the page and for the folder.
        std::os::unix::fs::symlink(Path::new(&d).join("index.html"), &page).unwrap();
        refused("a linked page");
        std::fs::remove_file(&page).unwrap();
        let linked = p.out.join("linked");
        std::os::unix::fs::symlink(&d, &linked).unwrap();
        for to in [linked.clone(), linked.join("")] {
            let e = export(&p, &to.to_string_lossy(), BundleProfile::Folder).unwrap_err();
            assert!(e.contains("is a symlink"), "{e}");
        }
        assert!(linked.is_symlink() && Path::new(&d).join("paper.pdf").is_file());
    }
    // An empty folder is fine; a file where a folder goes is not.
    let empty = p.out.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    export(&p, &empty.to_string_lossy(), BundleProfile::Folder).unwrap();
    let file = p.out.join("a-file");
    std::fs::write(&file, "x").unwrap();
    let e = export(&p, &file.to_string_lossy(), BundleProfile::Folder).unwrap_err();
    assert!(
        e.contains("is a file") && e.contains("folder profile writes a folder"),
        "{e}"
    );
    // A single-file export overwrites a file but not a folder, and says
    // what to pass instead.
    export(&p, &file.to_string_lossy(), BundleProfile::SingleFile).unwrap();
    let e = export(&p, &foreign.to_string_lossy(), BundleProfile::SingleFile).unwrap_err();
    assert!(
        e.contains("is a folder") && e.contains("pass a file path, such as"),
        "{e}"
    );
    assert!(
        e.contains(&foreign.join("paper.html").display().to_string()),
        "{e}"
    );
    // A folder that does not exist yet is named, with what the export needs.
    let gone = p.out.join("no-such-folder").join("paper.html");
    let e = export(&p, &gone.to_string_lossy(), BundleProfile::SingleFile).unwrap_err();
    assert!(
        e.contains("no-such-folder") && e.contains("inside a folder that already exists"),
        "{e}"
    );
}

#[test]
fn the_export_has_no_network_code() {
    // The app does not fetch: no http client is a dependency of core, and
    // the exporter opens no socket.
    let cargo = include_str!("../../Cargo.toml");
    for client in [
        "reqwest",
        "ureq",
        "hyper",
        "curl",
        "isahc",
        "attohttpc",
        "surf",
        "minreq",
    ] {
        assert!(!cargo.contains(client), "core depends on {client}");
    }
    let src = include_str!("../bundle.rs");
    for api in ["TcpStream", "std::net", "UdpSocket", "Command::new"] {
        assert!(
            !src.contains(&format!("{api}(")) && !src.contains(&format!("use {api}")),
            "bundle.rs uses {api}"
        );
    }
}

// ---- the manifest read back ---------------------------------------------

/// The manifest as its type reads it back.
fn read_back(m: &Value) -> Result<BundleManifest, String> {
    serde_json::from_value(m.clone()).map_err(|e| e.to_string())
}

#[test]
fn a_manifest_reads_back_as_its_type_which_refuses_what_it_forbids() {
    let p = project("manifest-schema", &recorded());
    let d = dest(&p, "m");
    export(&p, &d, BundleProfile::Folder).unwrap();
    let good = manifest_of(Path::new(&d));
    read_back(&good).unwrap();
    assert_eq!(
        good["paper"]["reader"],
        json!({"contents": "left", "measure": "default", "pdfLink": "off"})
    );
    for (f, msg) in [
        (
            &(|m: &mut Value| m.as_object_mut().unwrap().retain(|k, _| k != "theme"))
                as &dyn Fn(&mut Value),
            "`theme`",
        ),
        (&|m| m["formatVersion"] = 1.into(), "formatVersion 1"),
        (&|m| m["format"] = "other".into(), "`other`"),
        (&|m| m["extra"] = true.into(), "`extra`"),
        (
            &|m| {
                m["paper"]
                    .as_object_mut()
                    .unwrap()
                    .retain(|k, _| k != "reader")
            },
            "`reader`",
        ),
        // The reader block is closed: no open place or width reaches the
        // page.
        (&|m| m["paper"]["reader"] = "wide".into(), "\"wide\""),
        (&|m| m["paper"]["reader"]["contents"] = true.into(), "true"),
        (&|m| m["paper"]["reader"]["contents"] = "on".into(), "`on`"),
        (
            &|m| m["paper"]["reader"]["measure"] = "huge".into(),
            "`huge`",
        ),
        (&|m| m["paper"]["reader"]["pdfLink"] = "on".into(), "`on`"),
        (&|m| m["paper"]["reader"]["extra"] = true.into(), "`extra`"),
        (&|m| m["widgets"][0]["folder"] = Value::Null, "null"),
    ] {
        let mut m = good.clone();
        f(&mut m);
        let e = read_back(&m).unwrap_err();
        assert!(e.contains(msg), "{msg}: {e}");
    }
}

// ---- paper metadata -----------------------------------------------------

#[test]
fn the_front_matter_comes_from_the_article_and_the_head_from_the_sidecar() {
    // latexml's conversion of `\title{Towards {Private} Avatars\thanks{funded}}`,
    // `\author{Ada Lovelace\\University A \and Alan Turing\thanks{x}\\University~B}`
    // and an abstract.
    let html = concat!(
        "<article class=\"ltx_document ltx_authors_1line\">\n",
        "<h1 class=\"ltx_title ltx_title_document\">Towards Private Avatars<span class=\"ltx_pubnotes\"><span class=\"ltx_pubnotes_content\"><span class=\"ltx_pubnote ltx_role_thanks\"><span class=\"ltx_note_name\">Thanks: </span>funded</span></span></span></h1>\n",
        "<div class=\"ltx_authors\">\n<span class=\"ltx_creator ltx_role_author\">\n<span class=\"ltx_personname\">Ada Lovelace\n</span><span class=\"ltx_author_notes\"><span class=\"ltx_author_notes_content\">\n",
        "<span class=\"ltx_contact ltx_role_affiliation\"><span class=\"ltx_contact_name\">Affiliation: </span>University A\n</span></span></span></span>\n",
        "<span class=\"ltx_author_before\">  </span><span class=\"ltx_creator ltx_role_author\">\n<span class=\"ltx_personname\">Alan Turing\n</span>",
        "<span class=\"ltx_note ltx_note_frontmatter ltx_thanks_note ltx_role_thanks\"><sup class=\"ltx_note_mark\">†</sup><span class=\"ltx_note_outer\"><span class=\"ltx_note_content\"><sup class=\"ltx_note_mark\">†</sup><span class=\"ltx_note_type\">thanks: </span>x</span></span></span>",
        "<span class=\"ltx_author_notes\"><span class=\"ltx_author_notes_content\">\n<span class=\"ltx_contact ltx_role_affiliation\"><span class=\"ltx_contact_name\">Affiliation: </span>University B\n</span></span></span></span></div>\n",
        "<div id=\"abstract1\" class=\"ltx_abstract\"><h6 class=\"ltx_title ltx_title_abstract\">Abstract</h6>\n<p class=\"ltx_p\">We study 50% of <math alttext=\"f(x)\"><mi>f</mi><mo>\u{2061}</mo><mrow><mo>(</mo><mi>x</mi><mo>)</mo></mrow></math>.</p>\n</div>\n</article>"
    );
    let mut w = Vec::new();
    let f = front_matter(html, "main", &mut w);
    assert_eq!(f.title, "Towards Private Avatars");
    assert_eq!(
        f.authors,
        [
            ("Ada Lovelace".to_string(), vec!["University A".to_string()]),
            ("Alan Turing".to_string(), vec!["University B".to_string()])
        ]
    );
    assert_eq!(f.abstract_text.as_deref(), Some("We study 50% of f(x)."));
    // No meta lines: the description is the abstract, the language en.
    let h = head(&crate::widgets::Meta::default(), f.abstract_text.as_deref());
    assert_eq!(h.description, f.abstract_text);
    assert_eq!((h.language.as_str(), h.canonical), ("en", None));
    assert!(w.is_empty(), "{w:?}");

    let f = front_matter(
        "<article class=\"ltx_document\"><p>x</p></article>",
        "main",
        &mut w,
    );
    assert_eq!(
        (f.title.as_str(), f.authors.len(), f.abstract_text),
        ("main", 1, None)
    );
    assert_eq!(w.len(), 2);
    assert!(w.iter().all(|x| x.kind == BundleWarningKind::Metadata));

    // The meta lines win over the defaults; a url keeps what TeX escaped.
    let meta = |lines: &str| {
        crate::widgets::Paper::parse(&format!("mfw 2\n{lines}"))
            .unwrap()
            .meta
    };
    let m = meta(concat!(
        "meta|description|How gaze picks  objects | fast\n",
        "meta|language|pt-BR\n",
        "meta|canonical|https://example.org/p/~gaze/?q=50\\%\\_x##sec\n"
    ));
    let h = head(&m, Some("Long."));
    assert_eq!(
        h.description.as_deref(),
        Some("How gaze picks objects | fast")
    );
    assert_eq!(h.language, "pt-BR");
    assert_eq!(
        h.canonical.as_deref(),
        Some("https://example.org/p/~gaze/?q=50%_x#sec")
    );

    // An empty value is absent.
    let h = head(&meta("meta|language| \nmeta|canonical|\n"), None);
    assert_eq!((h.language.as_str(), h.canonical), ("en", None));
}

#[test]
fn the_events_name_the_profile_and_the_outcome() {
    let ok = Ok(BundleExported {
        path: "/x".into(),
        profile: BundleProfile::Folder,
        bytes: 5,
        widgets: 2,
        warnings: vec![],
    });
    let e = event(
        main_tex(),
        BundleProfile::Folder,
        &ok,
        maleficium_events::Actor::Agent,
    );
    let j = serde_json::to_value(&e).unwrap();
    assert_eq!(j["event"]["action"], "bundle.exported");
    assert_eq!(j["event"]["profile"], "folder");
    let bad = event(
        main_tex(),
        BundleProfile::SingleFile,
        &Err("no".into()),
        maleficium_events::Actor::User,
    );
    let j = serde_json::to_value(&bad).unwrap();
    assert_eq!(j["event"]["action"], "bundle.failed");
    assert_eq!(j["event"]["profile"], "single-file");
}

#[test]
fn a_preview_lands_in_a_scratch_folder_outside_the_project_and_the_next_run_replaces_it() {
    let p = project("preview", &recorded());
    let base = p.cx.dirs().data().join("bundle-previews");
    let before = files_under(&p.root);
    // A failed run leaves no folder behind.
    assert!(
        preview_bundle(
            &p.cx,
            &p.id,
            Utf8UnixPath::new("nothere.tex"),
            &CancelToken::new()
        )
        .is_err()
    );
    assert_eq!(std::fs::read_dir(&base).map(|d| d.count()).unwrap_or(0), 0);

    let r = preview_bundle(&p.cx, &p.id, main_tex(), &CancelToken::new()).unwrap();
    let html = PathBuf::from(&r.path);
    assert_eq!(html.file_name().unwrap(), "index.html");
    assert!(html.is_file());
    assert!(!html.starts_with(&p.root), "never inside the project");
    assert!(html.starts_with(&base));
    assert!(
        std::fs::read_to_string(&html)
            .unwrap()
            .contains("mfw-manifest")
    );
    assert_eq!(files_under(&p.root), before, "the project is untouched");

    // A stray file in the project's scratch folder is gone after the next run.
    let dir = html.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("stale.txt"), "old").unwrap();
    let again = preview_bundle(&p.cx, &p.id, main_tex(), &CancelToken::new()).unwrap();
    assert_eq!(again.path, r.path, "same folder per project");
    assert!(!dir.join("stale.txt").exists(), "only the latest is kept");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

/// A converter that runs until its cancel fires, as the engine's child
/// does; `started` once it runs.
#[derive(Default)]
struct UntilCancelled {
    started: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl reflow::convert::Converter for UntilCancelled {
    fn convert(
        &self,
        _cx: &Core,
        _main: &Path,
        _work: &Path,
        cancel: &CancelToken,
    ) -> reflow::convert::Conversion {
        self.started
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let t0 = std::time::Instant::now();
        while !cancel.is_cancelled() && t0.elapsed() < std::time::Duration::from_secs(30) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        reflow::convert::Conversion {
            html: Err(String::from("the conversion was cancelled")),
            errors: Vec::new(),
            log: String::new(),
        }
    }
}

/// The export's outcome once its job finished.
fn exported(p: &Project, job: &str) -> crate::compile::ExportOutcome {
    match crate::compile::poll(&p.cx, job, 30_000, 0).unwrap().outcome {
        Some(crate::compile::JobOutcome::Export(o)) => o,
        other => panic!("not a finished export: {other:?}"),
    }
}

/// Bundle and preview exports run as jobs in one slot per destination: a
/// second start queues behind the running export and a third joins the
/// queued one running the same export, another export supersedes the
/// queued one, and a cancel stops a queued job at once and a running one
/// through its conversion. An export reads the compiled outputs under the
/// outputs flock, waiting (cancellably) for a compile holding it, and
/// converts without it.
#[test]
fn exports_are_jobs_per_destination_and_a_cancel_stops_the_conversion() {
    use crate::compile::{JobStatus, cancel, start_export};
    use maleficium_events::Actor;
    let p = project("jobs", &recorded());
    let d = dest(&p, "job.html");
    let bundle = || Export::Bundle {
        dest: d.clone(),
        profile: BundleProfile::SingleFile,
    };
    let start = |e: Export| start_export(&p.cx, &p.id, main_tex(), e, Actor::User).unwrap();
    let events = p.cx.subscribe("test");
    let done = exported(&p, &start(bundle()).job);
    assert_eq!(done.status, JobStatus::Success, "{done:?}");
    // Its outcome reaches subscribers under the main it exports.
    let crate::session::SessionEvent::Job {
        kind, main, update, ..
    } = events.try_iter().last().unwrap();
    assert_eq!(
        (kind, main.as_str()),
        (crate::session::JobKind::Bundle, "main.tex")
    );
    assert!(
        matches!(update, crate::session::JobUpdate::Done(crate::compile::JobOutcome::Export(ref o)) if *o == done)
    );
    assert!(Path::new(&done.exported.unwrap().path).is_file());
    let preview = exported(&p, &start(Export::Preview { open: false }).job);
    let path = preview.exported.unwrap().path;
    assert!(path.ends_with("index.html") && !Path::new(&path).starts_with(&p.root));

    let converter = UntilCancelled::default();
    let started = converter.started.clone();
    p.cx.set_converter(std::sync::Arc::new(converter));
    let o = crate::outputs::outputs_of(&p.cx, &p.id, main_tex()).unwrap();
    let lock = std::fs::File::create(crate::compile::lock_path(&o)).unwrap();
    lock.lock().unwrap();
    let waiting = start(bundle());
    cancel(&p.cx, &waiting.job).unwrap();
    assert_eq!(exported(&p, &waiting.job).status, JobStatus::Cancelled);
    let held = start(bundle());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let is_started = || started.load(std::sync::atomic::Ordering::SeqCst);
    assert!(!is_started(), "the read waits for the compile");
    lock.unlock().unwrap();
    let t0 = std::time::Instant::now();
    while !is_started() && t0.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(is_started(), "released, the export reads and converts");
    lock.try_lock()
        .expect("no export holds the flock while it converts");
    drop(lock);
    cancel(&p.cx, &held.job).unwrap();
    assert_eq!(exported(&p, &held.job).status, JobStatus::Cancelled);

    let running = start(bundle());
    let queued = start(bundle());
    let joined = start(bundle());
    assert!(!queued.joined && queued.job != running.job, "{queued:?}");
    assert!(joined.joined && joined.job == queued.job, "{joined:?}");
    cancel(&p.cx, &queued.job).unwrap();
    assert_eq!(exported(&p, &queued.job).status, JobStatus::Cancelled);
    let t0 = std::time::Instant::now();
    cancel(&p.cx, &running.job).unwrap();
    let stopped = exported(&p, &running.job);
    assert_eq!(stopped.status, JobStatus::Cancelled, "{stopped:?}");
    assert_eq!(stopped.message, "export cancelled");
    assert!(t0.elapsed() < std::time::Duration::from_secs(10));

    // One preview slot per project: a preview of another main does not
    // join the queued preview of this one, it replaces it.
    let preview = || Export::Preview { open: false };
    let running = start(preview());
    let queued = start(preview());
    let other = start_export(
        &p.cx,
        &p.id,
        Utf8UnixPath::new("other.tex"),
        preview(),
        Actor::User,
    )
    .unwrap();
    assert!(!other.joined && other.job != queued.job, "{other:?}");
    let superseded = exported(&p, &queued.job);
    assert_eq!(superseded.status, JobStatus::Cancelled);
    assert_eq!(superseded.message, "export superseded");
    // The slot keeps only its last finished job: `other`, as there is no
    // other.tex.
    cancel(&p.cx, &running.job).unwrap();
    assert_eq!(exported(&p, &other.job).status, JobStatus::Failed);
}

#[test]
fn previews_of_different_projects_do_not_share_a_folder() {
    let a = project("preview-a", &recorded());
    let b = project_on("preview-b", &recorded(), a.cx.dirs().clone());
    let base = a.cx.dirs().data().join("bundle-previews");
    let ra = preview_bundle(&a.cx, &a.id, main_tex(), &CancelToken::new()).unwrap();
    let rb = preview_bundle(&b.cx, &b.id, main_tex(), &CancelToken::new()).unwrap();
    assert!(PathBuf::from(&rb.path).starts_with(&base));
    assert_ne!(ra.path, rb.path);
    assert!(PathBuf::from(&ra.path).is_file(), "b did not clear a");
}

#[test]
fn the_reader_mounts_every_widget_in_article_order_with_no_external_load() {
    let p = project("reader", &recorded());
    // Links in the article may point at the web; nothing loads from it.
    let outside = regex::Regex::new(r#"(?:src|data|action)=\"https?://|<link "#).unwrap();
    for (name, profile) in [
        ("one.html", BundleProfile::SingleFile),
        ("folder", BundleProfile::Folder),
    ] {
        let d = dest(&p, name);
        export(&p, &d, profile).unwrap();
        let path = if profile == BundleProfile::Folder {
            PathBuf::from(&d).join("index.html")
        } else {
            PathBuf::from(&d)
        };
        let html = std::fs::read_to_string(&path).unwrap();
        // The sidecar's order is the document's.
        let ids = ["fig-above", "fig-below", "fig-no-alt", "fig-demo"];
        let at: Vec<usize> = ids
            .iter()
            .map(|i| {
                html.find(&format!("<figure id=\"{i}\" data-widget=\"{i}\""))
                    .unwrap()
            })
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{name}: document order");
        assert_eq!(html.matches("data-widget=").count(), ids.len());
        assert_eq!(
            (
                html.matches("<img class=\"poster\"").count(),
                html.matches("<div class=\"poster m-no-poster\"").count()
            ),
            (3, 1),
            "{name}: fig-demo gives no poster"
        );
        let article = html.find("<article class=\"ltx_document\">").unwrap();
        assert!(article < at[0] && at[3] < html.find("</article>").unwrap());
        assert!(!outside.is_match(&html), "{name}: no external load");
        // The author's height is the typeset box only: on screen the widget's
        // content sets the height, and without a width= there is no fraction.
        let demo = &html[at[3]..html[at[3]..].find("</figure>").unwrap() + at[3]];
        assert!(demo.contains("style=\"--ar:303.50 / 227.62\""), "{demo}");
    }
}

// ---- the article --------------------------------------------------------

fn reader_html(d: &str, profile: BundleProfile) -> String {
    let path = if profile == BundleProfile::SingleFile {
        PathBuf::from(d)
    } else {
        PathBuf::from(d).join("index.html")
    };
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn the_reader_is_the_article_and_the_pdf_a_download() {
    let p = project("article", &recorded());
    let given = files_under(&p.root);
    let figure = regex::Regex::new(r#"<img src="([^"]+)" id="S1\.F3\.g1""#).unwrap();
    for (name, profile) in [
        ("one.html", BundleProfile::SingleFile),
        ("folder", BundleProfile::Folder),
    ] {
        let d = dest(&p, name);
        let r = export(&p, &d, profile).unwrap();
        let html = reader_html(&d, profile);
        for want in [
            ">Interactive Fixture</h1>",
            "Ada Lovelace",
            "class=\"ltx_abstract\"",
            "<nav class=\"m-contents\"",
            "<a href=\"#bib.bib1\"",
            "<math ",
        ] {
            assert!(html.contains(want), "{name}: {want}");
        }
        assert!(
            !html.contains("id=\"pdf-link\"") && !html.contains("data:application/pdf"),
            "{name}: no pdf link by default, and no pdf bytes"
        );
        assert!(
            !html.contains("<object") && !html.contains("id=\"widgets\""),
            "{name}"
        );
        assert!(
            r.warnings.iter().all(|w| matches!(
                w.kind,
                BundleWarningKind::Metadata | BundleWarningKind::PlaceholderPoster
            )),
            "{name}: {:?}",
            r.warnings
        );
        let src = figure.captures(&html).expect("the plain figure")[1].to_string();
        if profile == BundleProfile::SingleFile {
            assert!(src.starts_with("data:image/png;base64,"), "{name}");
        } else {
            assert!(src.starts_with("figures/"), "{name}: {src}");
            assert_eq!(
                std::fs::read(PathBuf::from(&d).join(&src)).unwrap(),
                std::fs::read(p.root.join("figures/demo.png")).unwrap()
            );
            assert!(PathBuf::from(&d).join("paper.pdf").is_file());
        }
    }
    // The conversion's scratch folder is gone, and nothing was written into
    // the project.
    let o = crate::outputs::outputs_of(&p.cx, &p.id, main_tex()).unwrap();
    assert!(
        !std::fs::read_dir(&o.outdir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("reader-export"))
    );
    assert_eq!(files_under(&p.root), given);
}

// ---- reader flags -------------------------------------------------------

#[test]
fn reader_flags_resolve_to_the_manifest_and_shape_the_page() {
    let flagged = format!(
        "{}reader|contents|off\nreader|measure|wide\nreader|pdflink|end\n",
        recorded()
    );
    let p = project("flags", &flagged);
    let link = regex::Regex::new(
        r#"<p class="m-pdf-link"><a id="pdf-link" href="([^"]+)" download="paper.pdf">Download PDF</a></p></article><footer class="m-colophon">"#,
    )
    .unwrap();
    converts_to(&p, Ok(clean_conversion()), &[]);
    for (name, profile) in [
        ("one.html", BundleProfile::SingleFile),
        ("folder", BundleProfile::Folder),
    ] {
        let d = dest(&p, name);
        export(&p, &d, profile).unwrap();
        if profile == BundleProfile::Folder {
            let m = manifest_of(Path::new(&d));
            assert_eq!(
                m["paper"]["reader"],
                json!({"contents": "off", "measure": "wide", "pdfLink": "end"})
            );
        }
        let html = reader_html(&d, profile);
        assert!(
            !html.contains("<nav class=\"m-contents\""),
            "{name}: contents:off omits the nav"
        );
        assert!(
            html.contains("<body class=\"m-reader\" data-contents=\"off\" data-measure=\"wide\">"),
            "{name}: the wide token overrides the column"
        );
        let href = link.captures(&html).map(|c| c[1].to_string());
        let want = if profile == BundleProfile::SingleFile {
            "data:application/pdf;base64,"
        } else {
            "paper.pdf"
        };
        assert!(
            href.as_ref().is_some_and(|h| h.starts_with(want)),
            "{name}: pdflink end ends the article with the link: {href:?}"
        );
    }
    // A token outside the closed sets is a malformed sidecar, never coerced.
    for bad in [
        "reader|contents|sideways",
        "reader|measure|huge",
        "reader|pdflink|on",
        "reader|width|wide",
    ] {
        let e = crate::widgets::Paper::parse(&format!("mfw 2\n{bad}\n")).unwrap_err();
        assert!(e.contains("a reader record"), "{bad}: {e}");
    }
}

#[test]
fn conversion_problems_are_reported_and_never_block_the_article() {
    let p = project("problems", &recorded());
    converts_to(
        &p,
        Ok(CONVERTED.to_string()),
        &[
            "Error:undefined:\\undefinedmacro The token \\undefinedmacro is not defined",
            "Error:a:2",
            "Error:a:3",
            "Error:a:4",
            "Error:a:5",
            "Error:a:6",
        ],
    );
    let d = dest(&p, "one.html");
    let r = export(&p, &d, BundleProfile::SingleFile).unwrap();
    let ks = kinds(&r);
    assert_eq!(
        ks.iter()
            .filter(|k| **k == BundleWarningKind::Conversion)
            .count(),
        2,
        "{:?}",
        r.warnings
    );
    assert!(ks.contains(&BundleWarningKind::Figure));
    // The undefined-macro detail line is not quoted with the other errors:
    // its macro gets its own warning with the package hint.
    let log = r
        .warnings
        .iter()
        .find(|w| w.message.contains("reported 5 errors"))
        .unwrap();
    assert!(
        !log.message.contains("\\undefinedmacro") && !log.message.contains("more"),
        "{}",
        log.message
    );
    let undef = r
        .warnings
        .iter()
        .find(|w| w.message.contains("\\undefinedmacro"))
        .unwrap();
    assert!(
        undef
            .message
            .contains("1 spot in the article shows raw TeX")
            && undef.message.contains("add it to your project folder"),
        "{}",
        undef.message
    );
    let fig = r
        .warnings
        .iter()
        .find(|w| w.kind == BundleWarningKind::Figure)
        .unwrap();
    assert!(fig.message.contains("figures/absent.png") && fig.message.contains("not found"));
    let html = reader_html(&d, BundleProfile::SingleFile);
    assert!(html.contains("ltx_missing_figure") && html.contains("\\undefinedmacro"));
    let article = &html[html.find("<article").unwrap()..html.find("</article>").unwrap()];
    for gone in [
        "onclick",
        "onerror",
        "javascript:",
        "alert(",
        "<script",
        "mfw-manifest",
    ] {
        assert!(!article.contains(gone), "{gone} reached the page");
    }
    // The event says the export warned.
    assert_eq!(
        event(
            main_tex(),
            BundleProfile::SingleFile,
            &Ok(r),
            maleficium_events::Actor::User
        )
        .kind,
        maleficium_events::EventKind::Warn
    );
}

#[test]
fn undefined_macros_export_grouped_with_the_package_hint() {
    // The origin paper's shape (e2e/fixtures/vendored/
    // on-the-origin-of-objects): its conversion names one undefined macro
    // and its article shows that macro's raw TeX throughout.
    let p = project("grouped", &recorded());
    let span = "<span class=\"ltx_ERROR undefined\">\\undefinedmacro</span>";
    let html = CONVERTED.replacen(
        span,
        "<span class=\"ltx_ERROR undefined\">\\eolang</span> \
         <span class=\"ltx_ERROR undefined\">\\eolang</span> \
         <span class=\"ltx_ERROR undefined\">\\eolang</span>",
        1,
    );
    assert_ne!(html, CONVERTED, "the fixture span changed");
    p.cx.set_converter(std::sync::Arc::new(Fixed {
        html: Ok(html),
        errors: Vec::new(),
        log: String::from(
            "3 warnings; 1 error; 1 undefined macro[\\eolang]\nConversion complete: 3 warnings; 1 error; 1 undefined macro[\\eolang]\n",
        ),
    }));
    let d = dest(&p, "grouped.html");
    let r = export(&p, &d, BundleProfile::SingleFile).unwrap();
    let undef: Vec<&BundleWarning> = r
        .warnings
        .iter()
        .filter(|w| w.message.contains("\\eolang"))
        .collect();
    assert_eq!(undef.len(), 1, "{:?}", r.warnings);
    assert!(
        undef[0]
            .message
            .contains("3 spots in the article show raw TeX")
            && undef[0].message.contains("add it to your project folder"),
        "{}",
        undef[0].message
    );
    let html = reader_html(&d, BundleProfile::SingleFile);
    assert!(html.contains("\\eolang"), "the article is still produced");
}

#[test]
fn missing_bundle_files_and_shell_escape_report_by_name() {
    let log = "1 warning; 2 missing files[eolang.sty, minted.sty]\nConversion complete: 1 warning; 2 missing files[eolang.sty, minted.sty]\n";
    let warnings = article_warnings(log, &[], &[]);
    let missing = warnings
        .iter()
        .find(|w| w.message.contains("eolang.sty"))
        .expect("a missing-file warning");
    assert_eq!(
        missing.message,
        super::super::compile::missing_package_text("eolang.sty")
    );
    let shell = warnings
        .iter()
        .find(|w| w.message.contains("minted"))
        .expect("a shell-escape warning");
    assert!(
        shell.message.contains("needs shell escape") && shell.message.contains("still produced"),
        "{}",
        shell.message
    );
    // The compile's own shell-escape signature reports the package too.
    let tex_log = "error: main.tex:3: Package minted Error: You must invoke LaTeX with the -shell-escape flag.\n";
    let warnings = article_warnings(tex_log, &[], &[]);
    assert!(
        warnings
            .iter()
            .any(|w| w.message.contains("minted needs shell escape")),
        "{warnings:?}"
    );
}

#[test]
fn a_join_error_is_reported_and_the_widgets_still_mount() {
    let p = project("join", &recorded());
    let three = clean_conversion().replacen("<span class=\"ltx_text m-widget\"></span>", "", 1);
    converts_to(&p, Ok(three), &[]);
    let d = dest(&p, "one.html");
    let r = export(&p, &d, BundleProfile::SingleFile).unwrap();
    let join = r
        .warnings
        .iter()
        .find(|w| w.kind == BundleWarningKind::WidgetJoin)
        .expect("a join warning");
    assert!(
        join.message.contains("3 widget placeholders") && join.message.contains("records 4"),
        "{}",
        join.message
    );
    let html = reader_html(&d, BundleProfile::SingleFile);
    let unplaced = html.find("<section class=\"m-unplaced\">").unwrap();
    assert_eq!(html[unplaced..].matches("data-widget=").count(), 4);
    assert_eq!(html.matches("data-widget=").count(), 4);
}

#[test]
fn a_conversion_with_no_html_refuses_the_export_and_writes_nothing() {
    let p = project("noconvert", &recorded());
    converts_to(
        &p,
        Err("the converter did not start: no such file".into()),
        &[],
    );
    for (name, profile) in [
        ("one.html", BundleProfile::SingleFile),
        ("folder", BundleProfile::Folder),
    ] {
        let d = dest(&p, name);
        let e = export(&p, &d, profile).unwrap_err();
        assert!(
            e.contains("could not be converted to HTML") && e.contains("no such file"),
            "{e}"
        );
        assert!(!PathBuf::from(&d).exists());
    }
    assert_eq!(std::fs::read_dir(&p.out).unwrap().count(), 0);
}

const CREAM: &str = include_str!("../../testdata/theme/cream-times.mfw");

/// The real sidecar with the theme a cream page in Times records.
fn themed_sidecar() -> String {
    format!("{}{}", recorded(), CREAM.strip_prefix("mfw 2\n").unwrap())
}

#[test]
fn the_page_css_and_every_widgets_tokens_come_from_the_sidecars_theme() {
    let p = project("themed", &themed_sidecar());
    let theme = crate::widgets::Paper::parse(CREAM).unwrap().theme;
    let d = dest(&p, "paper.html");
    export(&p, &d, BundleProfile::SingleFile).unwrap();
    let html = std::fs::read_to_string(&d).unwrap();
    assert!(html.contains(&theme.css().unwrap()));
    assert!(html.contains("--m-figure-bg:#FFF8E7;"));
    assert!(html.contains("\"TeX Gyre Termes\""));
    assert_eq!(island_json(&html, "mfw-theme"), theme.json());
    assert_eq!(
        island_json(&html, "mfw-theme")["dark"]["--m-figure-bg"],
        "#1C1F25"
    );

    let d = dest(&p, "paper");
    export(&p, &d, BundleProfile::Folder).unwrap();
    let css = std::fs::read_to_string(PathBuf::from(&d).join("theme/theme.css")).unwrap();
    assert_eq!(css, theme.css().unwrap());
    let index = std::fs::read_to_string(PathBuf::from(&d).join("index.html")).unwrap();
    assert_eq!(island_json(&index, "mfw-theme"), theme.json());
}

#[test]
fn the_reader_stylesheets_tokens_reach_every_widget() {
    let p = project(
        "styletokens",
        &format!("{}style|reader.css\n", themed_sidecar()),
    );
    std::fs::write(
        p.root.join("reader.css"),
        ".m-reader{--m-cat-1:#7A4A1E;--m-cat-2:t\\6fmato}\n.m-reader[data-theme=dark]{--m-cat-1:#D2A679}",
    )
    .unwrap();
    let d = dest(&p, "paper.html");
    let r = export(&p, &d, BundleProfile::SingleFile).unwrap();
    let html = std::fs::read_to_string(&d).unwrap();
    let theme = island_json(&html, "mfw-theme");
    assert_eq!(theme["light"]["--m-cat-1"], "#7A4A1E");
    assert_eq!(theme["dark"]["--m-cat-1"], "#D2A679");
    assert_eq!(theme["light"]["--m-cat-2"], "#EB6834");
    assert!(
        r.warnings
            .iter()
            .any(|w| w.kind == BundleWarningKind::ReaderStyle
                && w.message.contains("--m-cat-2: `t\\6fmato`")),
        "{:?}",
        r.warnings
    );
}

#[test]
fn a_hostile_theme_value_refuses_the_export() {
    let bad = themed_sidecar().replace(
        "theme|light|--m-figure-bg|#FFF8E7",
        "theme|light|--m-figure-bg|#fff}</style><script>alert(1)</script>",
    );
    let p = project("hostiletheme", &bad);
    let d = dest(&p, "paper.html");
    let e = export(&p, &d, BundleProfile::SingleFile).unwrap_err();
    assert!(e.contains("--m-figure-bg"), "{e}");
    assert!(!PathBuf::from(&d).exists());
}

// ---- in-app article ---------------------------------------------------------

#[test]
fn the_article_runs_every_widget_offline_and_the_preview_has_no_policy() {
    let p = project(
        "article-offline",
        &format!("{}reader|pdflink|top\n", recorded()),
    );
    let view = article_page(&p.cx, &p.id, main_tex()).unwrap();
    // The page's policy is the offline one, ahead of everything it runs,
    // and the only one: its widgets inherit it.
    let head = &view.html[view.html.find("<head>").unwrap() + "<head>".len()..];
    assert!(head.starts_with(&fold::meta_csp(fold::ARTICLE_TAB_POLICY)));
    assert!(view.html.contains("<body class=\"m-reader\" data-offline>"));
    let docs = island_json(&view.html, "mfw-widgets");
    assert_eq!(docs.as_object().unwrap().len(), 2, "every folder's page");
    // The browser preview is another page, with no policy.
    let r = preview_bundle(&p.cx, &p.id, main_tex(), &CancelToken::new()).unwrap();
    let html = std::fs::read_to_string(&r.path).unwrap();
    assert!(!html.contains("http-equiv") && html.contains("<body class=\"m-reader\">"));
    assert_eq!(island_json(&html, "mfw-widgets"), docs);
    assert!(html.contains("id=\"pdf-link\" href=\"data:application/pdf;base64,"));

    // The article's frame cannot download: no link and no pdf bytes, though
    // the manifest keeps the author's flag.
    assert!(
        !view.html.contains("id=\"pdf-link\"") && !view.html.contains("data:application/pdf"),
        "the article carries no pdf"
    );
    assert_eq!(
        island_json(&view.html, "mfw-manifest")["paper"]["reader"]["pdfLink"],
        "top"
    );
    assert_eq!(
        view.anchors
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["S1", "S1.SS1", "bib"],
        "sync still lists the headings"
    );
}

#[test]
fn an_article_lands_outside_the_project_and_the_next_run_replaces_it() {
    let p = project("article-outside", &recorded());
    let base = p.cx.dirs().data().join("article-previews");
    let before = files_under(&p.root);
    // A failed run leaves no folder behind.
    assert!(article_page(&p.cx, &p.id, Utf8UnixPath::new("nothere.tex")).is_err());
    assert_eq!(std::fs::read_dir(&base).map(|d| d.count()).unwrap_or(0), 0);

    article_page(&p.cx, &p.id, main_tex()).unwrap();
    let dir = preview_dir(&base, &p.root);
    assert!(dir.join("index.html").is_file());
    assert!(!dir.starts_with(&p.root), "never inside the project");
    assert_eq!(files_under(&p.root), before, "the project is untouched");

    // A stray file in the article folder is gone after the next run.
    std::fs::write(dir.join("stale.txt"), "old").unwrap();
    article_page(&p.cx, &p.id, main_tex()).unwrap();
    assert!(!dir.join("stale.txt").exists(), "only the latest is kept");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn an_article_for_an_unknown_root_fails_without_naming_a_path() {
    let cx = Core::default();
    let e = article_page(&cx, "no-such-root", main_tex()).unwrap_err();
    assert!(!e.is_empty() && !e.contains('/'), "{e}");
    assert!(preview_bundle(&cx, "no-such-root", main_tex(), &CancelToken::new()).is_err());
}

#[test]
fn the_source_digest_follows_the_sources_and_nothing_else() {
    let base = crate::test_scratch::dir("bundle-source-digest");
    let _ = std::fs::remove_dir_all(&base);
    let a = base.join("a");
    std::fs::create_dir_all(a.join("figs")).unwrap();
    std::fs::write(a.join("main.tex"), "\\documentclass{article}").unwrap();
    std::fs::write(a.join("figs/one.csv"), "1,2\n").unwrap();
    let d = |root: &Path, main: &str| {
        source_digest(root, Utf8UnixPath::new(main), BundleProfile::Folder).unwrap()
    };
    let first = d(&a, "main.tex");
    assert!(
        first.starts_with("sha256:") && first.len() == 7 + 64,
        "{first}"
    );
    assert_eq!(d(&a, "main.tex"), first, "stable across runs");
    let b = base.join("b");
    crate::test_scratch::copy_dir(&a, &b);
    assert_eq!(
        d(&b, "main.tex"),
        first,
        "a copied project has the same digest"
    );
    // Hidden files and folders are not sources.
    std::fs::create_dir_all(a.join(".cache/sub")).unwrap();
    std::fs::write(a.join(".cache/sub/fig.png"), "png").unwrap();
    std::fs::write(a.join(".hidden"), "x").unwrap();
    assert_eq!(d(&a, "main.tex"), first, "hidden files do not count");
    assert_ne!(d(&a, "other.tex"), first, "the main file counts");
    assert_ne!(
        source_digest(&a, main_tex(), BundleProfile::SingleFile).unwrap(),
        first,
        "the profile counts"
    );
    std::fs::write(a.join("figs/one.csv"), "1,3\n").unwrap();
    let edited = d(&a, "main.tex");
    assert_ne!(edited, first, "one changed byte counts");
    std::fs::rename(a.join("figs/one.csv"), a.join("figs/two.csv")).unwrap();
    assert_ne!(d(&a, "main.tex"), edited, "a renamed file counts");
}
