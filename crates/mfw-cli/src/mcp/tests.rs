use mfw_service::{Actor, ServiceConfig};

use super::*;
use std::path::PathBuf;

/// The operations no tool offers, and why.
const NOT_FOR_AGENTS: &[(RequestKind, &str)] = &[
    (RequestKind::MainSet, "the user's choice in the window"),
    (RequestKind::FileReadBytes, "bytes for the window's viewers"),
    (RequestKind::FileStat, "for the window's reload check"),
    (
        RequestKind::FileSave,
        "agents write text with their own tools",
    ),
    (
        RequestKind::FileRename,
        "agents rename with their own tools",
    ),
    (
        RequestKind::OutputPdfBytes,
        "`paper` `output` gives the pdf's path",
    ),
    (
        RequestKind::OutputsClean,
        "the user's command in the window",
    ),
    (
        RequestKind::TrashList,
        "agents keep the token of their own delete",
    ),
    (RequestKind::Macros, "for the editor's completion"),
    (RequestKind::FuzzyRank, "for the window's own lists"),
    (RequestKind::HistoryList, "the user's safety net"),
    (RequestKind::HistoryRestore, "the user's safety net"),
    (RequestKind::ArticleBuild, "for the window's Article tab"),
    (
        RequestKind::TexRemovable,
        "the user's command in the window",
    ),
    (RequestKind::TexRemove, "the user's command in the window"),
    (RequestKind::BufferSync, "window state"),
    (RequestKind::ViewReport, "window state"),
    (
        RequestKind::ProjectClose,
        "the window's: an agent's goes with it",
    ),
];

fn args(value: Value) -> JsonObject {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

fn run_in(cx: &Service, tool: &str, value: Value) -> Result<Value, String> {
    let agent = &cx.attach(ClientKind::Agent, "agent");
    call(agent, group(tool), args(value))
}

/// A service on the fake engine, and a granted project of one main file whose
/// engine runs play `script`.
fn project(name: &str, script: &str) -> (Service, String, std::path::PathBuf) {
    let cx = Service::new(ServiceConfig::scratch());
    let dir = mfw_project::test_scratch::dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.tex"), "\\section{Hi}\n").unwrap();
    std::fs::write(dir.join("fake-engine.jsonl"), script).unwrap();
    let grant = json!({"action": "grant", "path": dir});
    let id = run_in(&cx, "session", grant).unwrap()["rootId"]
        .as_str()
        .unwrap()
        .to_owned();
    (cx, id, dir)
}

/// Every operation is an action of one tool or withheld, never both.
#[test]
fn every_operation_is_offered_once_or_withheld() {
    for op in RequestKind::ALL {
        let offered = GROUPS
            .iter()
            .flat_map(|g| g.actions)
            .filter(|a| a.op == *op)
            .count();
        let withheld = NOT_FOR_AGENTS.iter().filter(|(k, _)| k == op).count();
        assert_eq!(offered + withheld, 1, "{op:?}");
    }
}

/// No tool reaches a withheld operation, whether its name comes as the
/// action, beside a real action, or as a field a request would carry.
#[test]
fn a_withheld_operation_has_no_way_in() {
    let agent = &Service::new(ServiceConfig::scratch()).attach(ClientKind::Agent, "agent");
    for (op, _) in NOT_FOR_AGENTS {
        let wire = serde_json::to_value(op).unwrap();
        let camel = wire.as_str().unwrap();
        let snake: String = camel
            .chars()
            .flat_map(|c| {
                let gap = c.is_ascii_uppercase().then_some('_');
                gap.into_iter().chain([c.to_ascii_lowercase()])
            })
            .collect();
        for name in [camel.to_owned(), snake, format!("{op:?}")] {
            assert!(group(&name).is_none(), "{name} is a tool");
            for g in GROUPS {
                let e = run(agent, g, args(json!({"action": name}))).unwrap_err();
                assert!(e.contains("has no action"), "{} {name}: {e}", g.tool);
                for a in g.actions {
                    for field in ["op", "params", "kind", "request"] {
                        let sent = json!({"action": a.name, field: name});
                        let e = run(agent, g, args(sent)).unwrap_err();
                        assert!(e.contains("unknown field"), "{} {}: {e}", g.tool, a.name);
                    }
                }
            }
        }
    }
}

/// A tool takes its action and the fields of all its actions, nothing else,
/// and a field means one type whichever action takes it.
#[test]
fn a_tool_takes_the_action_and_the_fields_of_its_operations() {
    for g in GROUPS {
        let input = g.input_schema();
        assert_eq!(input["additionalProperties"], false, "{}", g.tool);
        assert_eq!(
            input["properties"]["action"]["enum"],
            json!(g.action_names())
        );
        let mut fields = vec!["action".to_owned()];
        for a in g.actions {
            let schema = params(a.op);
            for (name, field) in properties(&schema) {
                let mut offered = input["properties"][name].clone();
                offered.as_object_mut().unwrap().remove("description");
                assert_eq!(offered, plain(field).0, "{} {} {name}", g.tool, a.name);
                fields.push(name.clone());
            }
        }
        fields.sort();
        fields.dedup();
        let have: Vec<_> = input["properties"].as_object().unwrap().keys().collect();
        assert_eq!(have, fields.iter().collect::<Vec<_>>(), "{}", g.tool);
    }
    let paper = group("paper").unwrap().input_schema();
    assert_eq!(paper["required"], json!(["action"]));
    let file = group("file").unwrap().input_schema();
    assert_eq!(file["required"], json!(["action", "rootId"]));
}

/// What a client reads before its first call stays small.
#[test]
fn every_tool_is_short() {
    let tools = tools();
    assert_eq!(tools.len(), 11);
    for t in &tools {
        let schema = serde_json::to_string(&t.input_schema).unwrap();
        let tokens = (schema.len() + t.description.as_deref().unwrap().len()) / 4;
        assert!(tokens < 1000, "{} takes about {tokens} tokens", t.name);
    }
    for g in GROUPS {
        assert!(g.actions.len() < 12, "{}", g.tool);
        let sentences = g.blurb.trim_end_matches('.').split(". ").count();
        assert!((2..=4).contains(&sentences), "{}: {sentences}", g.tool);
    }
}

/// The hints say the worst a tool does, and a gated write says its gate.
#[test]
fn the_hints_and_the_gates_are_told() {
    let hints = |pick: fn(&Annotations) -> bool| -> Vec<&str> {
        let with = GROUPS.iter().filter(|g| pick(&g.annotations));
        with.map(|g| g.tool).collect()
    };
    assert_eq!(
        hints(|a| a.read_only),
        ["file", "structure", "search", "sync"]
    );
    assert_eq!(
        hints(|a| a.destructive),
        ["file_mutate", "paper", "replace", "export_write"]
    );
    assert_eq!(
        hints(|a| a.open_world),
        ["paper", "structure", "export_write"]
    );
    let says = |tool: &str, text: &str| {
        let told = group(tool).unwrap().description();
        assert!(told.contains(text), "{told}");
    };
    says("file_mutate", "refused unless `confirm` repeats `rel`");
    says("replace", "`preview` first, then `apply` its token");
    says("replace", "Nothing is written when a file changed");
    says("export_write", "unless `overwrite` is true");
    says("structure", "cannot be cancelled, so tell the user");
    for starts in ["paper", "export_write"] {
        says(starts, tex_install!());
    }
}

/// A result that is no object comes as `result`, and a wrong call says how
/// to make it.
#[test]
fn a_call_answers_with_an_object_or_says_how_to_call() {
    let (cx, id, _) = project("mcp-answers", "");
    let read = json!({"action": "read", "rootId": id, "rel": "main.tex"});
    let read = run_in(&cx, "file", read).unwrap();
    assert_eq!(read, json!({"result": "\\section{Hi}\n"}));
    let outline = json!({"action": "outline", "rootId": id, "rel": "main.tex"});
    let outline = run_in(&cx, "structure", outline).unwrap();
    assert!(outline.get("result").is_none(), "{outline}");
    let definition = |text| {
        let at = json!({"action": "definition", "rootId": id, "rel": "main.tex", "line": 1, "col": 6, "text": text});
        run_in(&cx, "structure", at).unwrap()
    };
    assert_eq!(definition("\\ref{sec:hi}")["ref"]["key"], "sec:hi");
    assert_eq!(definition("plain words"), json!({"result": null}));
    let refused = |tool, sent| run_in(&cx, tool, sent).unwrap_err();
    let e = refused("paper", json!({"action": "start", "root_id": id}));
    assert!(e.contains("call paper as start(rootId, mainRel?)"), "{e}");
    let e = refused("paper", json!({}));
    assert!(e.contains("one of start, poll, cancel, output"), "{e}");
    let e = refused("paper", json!({"action": 3}));
    assert_eq!(e, "action is a string, not 3");
    let dest = mfw_project::test_scratch::dir("mcp-taken.zip");
    std::fs::write(&dest, "held").unwrap();
    let e = refused(
        "export_write",
        json!({"action": "zip", "rootId": id, "dest": dest}),
    );
    assert!(e.contains("pass `overwrite`: true to replace it"), "{e}");
}

/// Every action succeeds once over one project, on the fake engine.
#[test]
fn every_action_answers() {
    let converted = r#"<article class="ltx_document"><section class="ltx_section" id="S1"><h2 class="ltx_title ltx_title_section">Hi</h2></section></article>"#;
    let synctex =
        json!({"synctex": [{"out": "Page:3"}, {"out": "Input:main.tex"}, {"out": "Line:1"}]});
    let script = [
        json!({"compile": [
            {"write": {"path": "{outdir}/main.pdf", "text": "%PDF%%EOF"}},
            {"write": {"path": "{outdir}/fake-engine.jsonl", "text": synctex.to_string()}},
        ]}),
        json!({"compile": [{"exit": 1}]}),
        json!({"convert": [{"write": {"path": "{out}", "text": converted}}]}),
    ]
    .map(|line| line.to_string())
    .join("\n");
    let (cx, id, dir) = project("mcp-every", &script);
    let out = mfw_project::test_scratch::dir("mcp-every-out");
    std::fs::create_dir_all(&out).unwrap();
    let mut answered = Vec::new();
    // A call with `rootId` and, where the action takes one, `mainRel`.
    let mut ask = |tool: &'static str, name: &'static str, sent: Value| {
        let action = group(tool).unwrap().action(name).unwrap();
        let mut sent = args(sent);
        sent.insert("action".to_owned(), json!(name));
        for (field, _) in properties(&params(action.op)) {
            match field.as_str() {
                "rootId" => sent.insert(field.clone(), json!(id)),
                "mainRel" => sent.insert(field.clone(), json!("main.tex")),
                _ => None,
            };
        }
        answered.push((tool, name));
        run_in(&cx, tool, Value::Object(sent)).unwrap_or_else(|e| panic!("{tool} {name}: {e}"))
    };
    let query = json!({"pattern": "Hi"});

    ask("session", "grant", json!({"path": dir}));
    assert_eq!(
        ask("session", "info", json!({}))["projects"][0]["rootId"],
        id
    );
    let log = ask("session", "log", json!({"kinds": ["session"]}));
    assert_eq!(log["result"][0]["kind"]["what"]["type"], "projectOpened");
    ask("file", "read", json!({"rel": "main.tex"}));
    ask("file", "list", json!({}));
    let found = ask("search", "search", json!({"query": query}));
    assert_eq!(found["hits"], 1);
    let files = ask("search", "find_files", json!({"name": "main"}));
    assert_eq!(files["result"][0]["rel"], "main.tex");

    let job = ask("paper", "start", json!({}))["job"].clone();
    let done = ask("paper", "poll", json!({"job": job, "waitMs": 60_000}));
    assert_eq!(done["outcome"]["status"], "success");
    let output = ask("paper", "output", json!({}));
    let path = |text: &Value| PathBuf::from(text.as_str().unwrap());
    let pdf = path(&done["outcome"]["pdfPath"]);
    assert_eq!(path(&output["stamp"]["path"]), pdf);
    let page = ask("sync", "forward", json!({"texRel": "main.tex", "line": 1}));
    assert_eq!(page["page"], 3);
    let source = ask("sync", "inverse", json!({"page": 1, "x": 1, "y": 1}));
    assert_eq!(source, json!({"rel": "main.tex", "line": 1}));

    let outline = ask("structure", "outline", json!({"rel": "main.tex"}));
    assert_eq!(outline["entries"].as_array().unwrap().len(), 1, "{outline}");
    for name in ["file_graph", "labels_refs", "citations"] {
        assert_eq!(ask("structure", name, json!({}))["main"], "main.tex");
    }
    let at = json!({"rel": "main.tex", "line": 1, "col": 1});
    ask("structure", "definition", at);
    let converted = ask("structure", "document_structure", json!({}));
    assert_eq!(converted["sections"].as_array().unwrap().len(), 1);

    let plan = ask(
        "replace",
        "preview",
        json!({"query": query, "replacement": "Ho"}),
    );
    let batch = ask("replace", "apply", json!({"token": plan["token"]}))["batch"].clone();
    ask("replace", "undo", json!({"batch": batch}));
    let gone = ask(
        "file_mutate",
        "delete",
        json!({"rel": "main.tex", "confirm": "main.tex"}),
    );
    let back = ask("file_mutate", "undo", json!({"token": gone["token"]}));
    assert_eq!(back["result"], "main.tex");

    ask("scaffold", "list", json!({}));
    let made = json!({"template": "welcome", "parent": out});
    assert_eq!(ask("scaffold", "create", made)["main"], "welcome.tex");
    ask("scaffold", "add_interactive_package", json!({}));

    ask("export_write", "pdf", json!({"dest": out.join("a.pdf")}));
    ask("export_write", "zip", json!({"dest": out.join("a.zip")}));
    let bundle = json!({"dest": out.join("web"), "profile": "folder"});
    let bundle = ask("export_write", "bundle", bundle)["job"].clone();
    let preview = ask("export_write", "preview", json!({"open": false}))["job"].clone();
    for job in [bundle, preview] {
        let done = ask("paper", "poll", json!({"job": job, "waitMs": 60_000}));
        let wrote = done["outcome"]["exported"]["path"].as_str();
        let wrote = wrote.unwrap_or_else(|| panic!("{done}"));
        assert!(std::path::Path::new(wrote).exists(), "{wrote}");
    }

    // After a failed compile a pdf export says it is older.
    let job = ask("paper", "start", json!({}))["job"].clone();
    let done = ask("paper", "poll", json!({"job": job, "waitMs": 60_000}));
    assert_eq!(done["outcome"]["status"], "failed");
    let pdf = ask("export_write", "pdf", json!({"dest": out.join("b.pdf")}));
    let says = pdf["warning"].as_str().unwrap();
    assert!(says.contains("older than the last compile"), "{says}");

    let missed: Vec<_> = GROUPS
        .iter()
        .flat_map(|g| g.actions.iter().map(|a| (g.tool, a.name)))
        .filter(|one| !answered.contains(one))
        .collect();
    assert_eq!(
        missed,
        [("paper", "cancel")],
        "only a running job is cancelled"
    );
}

#[test]
fn describe_gives_the_exact_fields_and_the_guide() {
    let cx = &Service::new(ServiceConfig::scratch());
    let ask = |sent| run_in(cx, DESCRIBE, sent);
    let one = ask(json!({"tool": "file_mutate", "action": "undo"})).unwrap();
    assert_eq!(one["actions"].as_array().unwrap().len(), 1);
    assert_eq!(
        one["actions"][0]["params"]["required"],
        json!(["rootId", "token"])
    );
    let scaffold = ask(json!({"tool": "scaffold"})).unwrap();
    assert_eq!(scaffold["actions"].as_array().unwrap().len(), 3);
    assert_eq!(
        ask(json!({"tool": "scaffold", "action": null})).unwrap(),
        scaffold
    );
    let guide = scaffold["guide"].as_str().unwrap();
    assert!(guide.contains("\\interactive"), "{guide}");
    assert!(ask(json!({"tool": "nope"})).unwrap_err().contains("paper"));
    assert!(ask(json!({"tool": "paper", "x": 1})).is_err());
}

/// A client on a duplex: what it sends, and the reply to a request id.
struct Client {
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::io::DuplexStream>>,
}

impl Client {
    async fn send(&mut self, messages: &[Value]) {
        use tokio::io::AsyncWriteExt;
        let text: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let stream = self.lines.get_mut().get_mut();
        stream.write_all(text.as_bytes()).await.unwrap();
    }

    async fn reply(&mut self, id: u64) -> Value {
        let wait = std::time::Duration::from_secs(60);
        let line = tokio::time::timeout(wait, self.lines.next_line()).await;
        let line = line.expect("a reply in time").unwrap().expect("a reply");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply["result"].clone()
    }

    async fn call(&mut self, id: u64, tool: &str, args: Value) -> Value {
        let params = json!({"name": tool, "arguments": args});
        self.send(&[json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params})])
            .await;
        let result = self.reply(id).await;
        assert_eq!(result["isError"], false, "{result}");
        result["structuredContent"].clone()
    }
}

/// A client that sends its whole handshake at once gets every answer. Its
/// compile runs as the agent's after the window's, a second start joins it, and
/// it is told what the window has not saved.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_shakes_hands_in_one_write_and_compiles() {
    use mfw_service::session::SessionEvent;
    use tokio::io::AsyncBufReadExt;

    let script = r#"{"compile": [{"out": "hello"}, {"write": {"path": "{outdir}/main.pdf", "text": "%PDF"}}]}"#;
    let (cx, root, _) = project("mcp-duplex", script);
    let window = cx.attach(ClientKind::Window, "window");
    let events = window.subscribe();
    let typed = json!({"rootId": root, "rel": "main.tex", "text": "\\section{Typed}\n"});
    let typed = json!({"op": "bufferSync", "params": typed});
    window.call(serde_json::from_value(typed).unwrap()).unwrap();
    // A held outputs lock keeps the window's compile running.
    let id = serde_json::from_value(json!(root)).unwrap();
    let main: mfw_project::fs::Rel = serde_json::from_value(json!("main.tex")).unwrap();
    let out = mfw_project::outputs::outputs_of(&cx.project(id).unwrap(), &main).unwrap();
    let free = mfw_project::proc::CancelToken::new();
    let lock = mfw_project::outputs::lock(&out, &free, &mut || {}).unwrap();
    let running = json!({"op": "compileStart", "params": {"rootId": root}});
    let running = window.call(serde_json::from_value(running).unwrap());
    let Ok(mfw_service::api::Response::CompileStart(running)) = running else {
        panic!("{running:?}");
    };
    let (near, far) = tokio::io::duplex(1 << 16);
    let server = tokio::spawn(async move { serve(far, &cx, &CancellationToken::new()).await });
    let mut client = Client {
        lines: tokio::io::BufReader::new(near).lines(),
    };
    let hello = json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "test", "version": "0"},
    });
    client
        .send(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        ])
        .await;
    let info = client.reply(1).await["serverInfo"].clone();
    assert_eq!(info["name"], "maleficium");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    let listed = client.reply(2).await;
    assert_eq!(listed["tools"].as_array().unwrap().len(), 11);

    let start = json!({"action": "start", "rootId": root});
    let started = client.call(5, "paper", start.clone()).await;
    assert_eq!(started["joined"], false);
    assert_ne!(started["job"], running.job);
    let joined = client.call(3, "paper", start).await;
    assert_eq!(
        (&joined["job"], &joined["joined"]),
        (&started["job"], &json!(true))
    );
    drop(lock);
    assert_eq!(started["mainRel"], "main.tex");
    assert_eq!(started["unsaved"], json!(["main.tex"]));
    let poll = json!({"action": "poll", "job": started["job"], "waitMs": 60_000});
    let record = client.call(4, "paper", poll).await;
    assert_eq!(record["outcome"]["kind"], "compile", "{record}");
    assert_eq!(record["outcome"]["status"], "success", "{record}");
    let by_agent = |event| matches!(event, SessionEvent::Job { job, .. } if started["job"] == job.id && job.actor == Actor::Agent);
    assert!(events.try_iter().any(by_agent));

    // The log has the session's start, the agent by its own name, and only
    // the compile that was the agent's.
    let log = client.call(6, "session", json!({"action": "log"})).await;
    let entries = log["result"].as_array().unwrap();
    let of = |kind: &str| {
        let ours = entries.iter().filter(|e| e["kind"]["what"]["type"] == kind);
        ours.cloned().collect::<Vec<_>>()
    };
    assert_eq!(entries[0], of("started")[0], "{log}");
    assert_eq!(entries[0]["kind"]["what"]["pid"], std::process::id());
    let connected = of("agentConnected");
    let name = &connected.last().unwrap()["kind"]["what"]["name"];
    assert_eq!(name, "test", "{log}");
    let compiles = of("started")
        .into_iter()
        .filter(|e| e["kind"]["type"] == "compile");
    let compiles: Vec<_> = compiles
        .map(|e| (e["actor"].clone(), e["kind"]["job"].clone()))
        .collect();
    assert_eq!(
        compiles,
        [
            (json!("user"), json!(running.job)),
            (json!("agent"), started["job"].clone())
        ]
    );

    drop(client);
    server.await.unwrap().unwrap();
}
