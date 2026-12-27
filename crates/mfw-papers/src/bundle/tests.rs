use super::*;

/// `path` as a destination an export may write over.
fn over(path: &str, profile: BundleProfile) -> BundleDest {
    BundleDest {
        path: path.to_string(),
        profile,
        overwrite: true,
    }
}

#[test]
fn an_export_never_replaces_the_project_or_a_file_it_uses() {
    let dir = mfw_project::test_scratch::dir("bundle-spelled");
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("Site/Paper");
    std::fs::create_dir_all(&root).unwrap();
    let root = dunce::canonicalize(root).unwrap();
    // An earlier export in both, so nothing else keeps them.
    let earlier = "<meta name=generator content=\"Maleficium 1.0.0 (folder)\">";
    for at in ["Site", "Site/Paper"] {
        std::fs::write(dir.join(at).join("index.html"), earlier).unwrap();
    }
    let mut spelled = vec![("Site/Paper", "inside"), ("Site", "contains")];
    if cfg!(any(windows, target_os = "macos")) {
        spelled.extend([("Site/PAPER", "inside"), ("SITE", "contains")]);
    }
    for (at, why) in spelled {
        let to = dir.join(at);
        let e = check_destination(&root, &over(&to.to_string_lossy(), BundleProfile::Folder));
        assert!(e.is_err_and(|e| String::from(e).contains(why)), "{at}");
    }

    // A figure outside the project, under a second name of the same file.
    let [figure, second] = ["figure.svg", "second.html"].map(|f| dir.join(f));
    std::fs::write(&figure, "<svg/>").unwrap();
    std::fs::hard_link(&figure, &second).unwrap();
    let used = [dunce::canonicalize(&figure).unwrap()];
    for out in [&figure, &second, &dir] {
        let e = check_sources(out, &used);
        assert!(e.is_err_and(|e| e.contains("the paper uses")), "{out:?}");
    }
    assert_eq!(check_sources(&dir.join("new.html"), &used), Ok(()));
}

#[test]
fn a_folder_that_changed_during_the_export_is_not_replaced() {
    let dir = mfw_project::test_scratch::dir("bundle-changed");
    let _ = std::fs::remove_dir_all(&dir);
    let [root, stage, out] = ["proj", "stage", "paper"].map(|d| {
        std::fs::create_dir_all(dir.join(d)).unwrap();
        dunce::canonicalize(dir.join(d)).unwrap()
    });
    let d = out.to_string_lossy();
    let page = out.join("index.html");
    // A host may add tags: still the folder's own page.
    std::fs::write(
        &page,
        "<title>A</title><link rel=icon href=/i.png><meta name=generator content=\"Maleficium 1.0.0 (folder)\">",
    )
    .unwrap();
    std::fs::write(out.join("paper.pdf"), "%PDF").unwrap();
    assert_eq!(
        check_destination(&root, &over(&d, BundleProfile::Folder)).as_deref(),
        Ok(out.as_path())
    );

    std::fs::write(stage.join("index.html"), "new").unwrap();
    // An export that came at the same moment stays when nothing said to
    // overwrite.
    let new_only = BundleDest {
        overwrite: false,
        ..over(&d, BundleProfile::Folder)
    };
    let names = || {
        let entries = std::fs::read_dir(&out).unwrap().flatten();
        let mut names: Vec<_> = entries.map(|e| e.file_name()).collect();
        names.sort();
        names
    };
    let before = names();
    let e = place(&stage, &out, &new_only, &[]).unwrap_err();
    assert!(e.contains("already exists"), "{e}");
    assert_eq!(names(), before);
    // One that cannot take the folder's place leaves it whole.
    let e = place(
        &dir.join("missing"),
        &out,
        &over(&d, BundleProfile::Folder),
        &[],
    )
    .unwrap_err();
    assert!(e.contains("cannot place the bundle"), "{e}");
    assert_eq!(names(), before);
    // Nor does one that turns out to hold what the paper uses.
    let used = [out.join("paper.pdf")];
    let e = place(&stage, &out, &over(&d, BundleProfile::Folder), &used).unwrap_err();
    assert!(e.contains("which the paper uses"), "{e}");
    assert_eq!(names(), before);
    std::fs::write(&page, "<title>Mine</title>").unwrap();
    let e = place(&stage, &out, &over(&d, BundleProfile::Folder), &[]).unwrap_err();
    assert!(e.contains("not the page of a folder export"), "{e}");
    assert_eq!(names(), before);
    assert_eq!(
        std::fs::read_to_string(&page).unwrap(),
        "<title>Mine</title>"
    );
    // A folder that appeared where one file goes stays too.
    let e = place(&stage, &out, &over(&d, BundleProfile::SingleFile), &[]).unwrap_err();
    assert!(e.contains("is a folder"), "{e}");
    assert_eq!(names(), before);
}

#[test]
fn the_front_matter_comes_from_the_article_and_the_head_from_the_sidecar() {
    // latexml's conversion of `\title{Towards {Private} Avatars\thanks{funded}}`
    // and an abstract.
    let html = concat!(
        "<article class=\"ltx_document ltx_authors_1line\">\n",
        "<h1 class=\"ltx_title ltx_title_document\">Towards Private Avatars<span class=\"ltx_pubnotes\"><span class=\"ltx_pubnotes_content\"><span class=\"ltx_pubnote ltx_role_thanks\"><span class=\"ltx_note_name\">Thanks: </span>funded</span></span></span></h1>\n",
        "<div id=\"abstract1\" class=\"ltx_abstract\"><h6 class=\"ltx_title ltx_title_abstract\">Abstract</h6>\n<p class=\"ltx_p\">We study 50% of <math alttext=\"f(x)\"><mi>f</mi><mo>\u{2061}</mo><mrow><mo>(</mo><mi>x</mi><mo>)</mo></mrow></math>.</p>\n</div>\n</article>"
    );
    let mut w = Vec::new();
    let f = front_matter(html, "main", &mut w);
    assert_eq!(f.title, "Towards Private Avatars");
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
    assert_eq!((f.title.as_str(), f.abstract_text), ("main", None));
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].kind, BundleWarningKind::Metadata);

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
fn missing_bundle_files_and_shell_escape_report_by_name() {
    let log = "1 warning; 2 missing files[eolang.sty, minted.sty]\nConversion complete: 1 warning; 2 missing files[eolang.sty, minted.sty]\n";
    let warnings = article_warnings(log, &[], &[]);
    let missing = warnings
        .iter()
        .find(|w| w.message.contains("eolang.sty"))
        .expect("a missing-file warning");
    assert_eq!(
        missing.message,
        mfw_structure::missing_package_text("eolang.sty")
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
