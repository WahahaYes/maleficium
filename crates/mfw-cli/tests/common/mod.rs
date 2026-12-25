//! What the endpoint's tests share: a data dir of their own, and an MCP client.

use std::time::Duration;

use mfw_project::Dirs;
use mfw_project::endpoint::{self, Endpoint};
use mfw_project::test_scratch::dir as scratch;
use serde_json::{Value, json};
use tokio::runtime::Runtime;

/// How long anything here may take before the test fails.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// A data dir of this test's own, and what its connections run in.
pub struct Case {
    pub dirs: Dirs,
    pub endpoint: Endpoint,
    pub runtime: Runtime,
}

impl Case {
    pub fn new(name: &str) -> Self {
        let dirs = Dirs::under(&scratch(name));
        Self {
            endpoint: endpoint::path(&dirs).unwrap(),
            runtime: Runtime::new().unwrap(),
            dirs,
        }
    }
}

impl Drop for Case {
    /// A killed host leaves its socket, and every host its lock.
    fn drop(&mut self) {
        #[cfg(unix)]
        for end in ["sock", "lock"] {
            let file = std::path::PathBuf::from(self.endpoint.to_string()).with_extension(end);
            let _ = std::fs::remove_file(file);
        }
    }
}

/// An MCP client, by how it sends text and gets lines.
pub trait Client {
    fn send(&mut self, text: &str);

    /// The next line, or none when the server is gone.
    fn line(&mut self) -> Option<String>;

    fn reply(&mut self, id: u64) -> Value {
        let line = self.line().expect("a reply");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    /// Says hello as the agent `name`, all in one write. Some clients write
    /// their ids as floats.
    fn shake_hands(&mut self, name: &str) {
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": name, "version": "0"},
        });
        let messages = [
            json!({"jsonrpc": "2.0", "id": 1.0, "method": "initialize", "params": hello}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2.0, "method": "tools/list"}),
        ];
        self.send(&messages.map(|m| format!("{m}\n")).concat());
        assert_eq!(self.reply(1)["result"]["serverInfo"]["name"], "maleficium");
        let tools = self.reply(2)["result"]["tools"].clone();
        assert_eq!(tools.as_array().unwrap().len(), 11);
    }

    fn ask(&mut self, id: u64, tool: &str, args: Value) {
        let params = json!({"name": tool, "arguments": args});
        let call = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params});
        self.send(&format!("{call}\n"));
    }

    /// What a tool answers, or why it refuses.
    fn call(&mut self, id: u64, tool: &str, args: Value) -> Result<Value, String> {
        self.ask(id, tool, args);
        let reply = self.reply(id);
        let result = &reply["result"];
        if result["isError"] == false {
            Ok(result["structuredContent"].clone())
        } else {
            Err(reply.to_string())
        }
    }

    /// Opens a project of one main file, whose compiles play `script`, and
    /// gives its id.
    fn grant(&mut self, id: u64, name: &str, script: Value) -> Value {
        let project = scratch(name);
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("main.tex"), "Hi\n").unwrap();
        let script = json!({ "compile": script }).to_string();
        std::fs::write(project.join("fake-engine.jsonl"), script).unwrap();
        let grant = json!({"action": "grant", "path": project});
        self.call(id, "session", grant).unwrap()["rootId"].clone()
    }
}
