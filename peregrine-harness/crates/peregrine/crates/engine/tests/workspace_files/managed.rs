//! Two independent editor clients use the real RPC handler and pinned Telos
//! journal/writer, not a fake authorization response or replacement disk
//! writer.

use peregrine_engine::workspace_files::{ManagedWorkspaceWriter, WorkspaceFiles};
use peregrine_proto::WorkspaceFileText;
use peregrine_rpc::{RpcClient, methods};
use serde_json::{Value, json};
use telos_harness::workspace::{Actor, Admission, Coordinator, Scope};

use super::{assemble, init_repo};

async fn read(client: &RpcClient, path: &str) -> WorkspaceFileText {
	serde_json::from_value(
		client
			.call(methods::READ_WORKSPACE_FILE, json!({"chatId": "chat", "path": path}))
			.await
			.expect("read RPC"),
	)
	.expect("read shape")
}

fn save(file: &WorkspaceFileText, text: &str) -> Value {
	json!({
		 "chatId": "chat", "path": file.path, "text": text,
		 "expectedCheckoutId": file.checkout_id,
		 "expectedContentHash": file.content_hash,
		 "encoding": "utf8Bom", "lineEnding": "crlf",
	})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editor_clients_refuse_queued_writer_then_progress_after_release_without_losing_bytes() {
	let temp = tempfile::tempdir().expect("tempdir");
	let root = temp.path().join("repo");
	init_repo(&root).await;
	let original = "\u{feff}pub fn answer() -> u8 { 42 }\r\n";
	std::fs::write(root.join("src/lib.rs"), original).unwrap();
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		std::fs::set_permissions(root.join("src/lib.rs"), std::fs::Permissions::from_mode(0o640))
			.unwrap();
	}
	let scope = Scope { tenant: "local-device".into(), repo: "synthetic-repo".into() };
	let state_dir = temp.path().join("host-state");
	let first = Coordinator::new(&state_dir, scope.clone()).unwrap();
	let second = Coordinator::new(&state_dir, scope).unwrap();
	let now = chrono::Utc::now().timestamp();
	first.index_rust(&root, "src/lib.rs", now).unwrap();
	let actor_a = Actor { task: "task-a".into(), agent: "editor-a".into() };
	let actor_b = Actor { task: "task-b".into(), agent: "editor-b".into() };
	let writes = ["src/lib.rs::*".into()];
	let a = first
		.claim(actor_a.clone(), &writes, &[], 600, now)
		.unwrap();
	let b = second
		.claim(actor_b.clone(), &writes, &[], 600, now)
		.unwrap();
	assert_eq!(a.admission, Admission::Active);
	assert!(matches!(b.admission, Admission::Queued { .. }));

	// Each host resolves its own device-owned chat, never trusting actor/root/
	// ticket fields from the editor payload. Both hosts share one lock domain.
	let mut core_a = assemble(&temp.path().join("host-a"), "device-a");
	let mut core_b = assemble(&temp.path().join("host-b"), "device-b");
	for core in [&mut core_a, &mut core_b] {
		core
			.workspace
			.create_space("space", &core.device_id, &root.to_string_lossy(), None, true)
			.unwrap();
		core
			.workspace
			.create_chat("chat", Some("space"), None, None, None)
			.unwrap();
	}
	core_a.workspace_files = WorkspaceFiles::new_managed(
		core_a.repos.clone(),
		core_a.workspace.clone(),
		&core_a.device_id,
		ManagedWorkspaceWriter::new(first.clone(), actor_a.clone(), a.id, &root).unwrap(),
	);
	core_b.workspace_files = WorkspaceFiles::new_managed(
		core_b.repos.clone(),
		core_b.workspace.clone(),
		&core_b.device_id,
		ManagedWorkspaceWriter::new(second, actor_b, b.id, &root).unwrap(),
	);
	let client_a = peregrine_rpc::memory_client(core_a.rpc_service());
	let client_b = peregrine_rpc::memory_client(core_b.rpc_service());
	let read_a = read(&client_a, "src/lib.rs").await;
	let read_b = read(&client_b, "src/lib.rs").await;
	let mut spoofed = save(&read_b, "pub fn answer() -> u8 { 99 }\n");
	spoofed["actor"] = json!({"task": "task-a", "agent": "editor-a"});
	spoofed["ticket"] = json!(a.id);
	spoofed["root"] = json!(root);
	let refused = client_b
		.call(methods::WRITE_WORKSPACE_FILE, spoofed)
		.await
		.unwrap_err();
	assert!(refused.to_string().contains("no active lease"), "{refused}");
	assert_eq!(std::fs::read(root.join("src/lib.rs")).unwrap(), original.as_bytes());

	let winner = "pub fn answer() -> u8 { 43 }\n";
	let written = client_a
		.call(methods::WRITE_WORKSPACE_FILE, save(&read_a, winner))
		.await
		.unwrap();
	assert_eq!(written["status"], "written");
	let winner_bytes = "\u{feff}pub fn answer() -> u8 { 43 }\r\n";
	assert_eq!(std::fs::read(root.join("src/lib.rs")).unwrap(), winner_bytes.as_bytes());

	// Ordinary revision conflict shape survives governance. A queued client
	// cannot overwrite, and release does not make its old revision fresh.
	let stale = client_b
		.call(methods::WRITE_WORKSPACE_FILE, save(&read_b, winner))
		.await
		.unwrap();
	assert_eq!(stale["status"], "conflict");
	assert_eq!(stale["reason"], "changed");
	first
		.release(&actor_a, a.id, chrono::Utc::now().timestamp())
		.unwrap();
	let fresh_b = read(&client_b, "src/lib.rs").await;
	let next = client_b
		.call(methods::WRITE_WORKSPACE_FILE, save(&fresh_b, "pub fn answer() -> u8 { 44 }\n"))
		.await
		.unwrap();
	assert_eq!(next["status"], "written");
	let final_bytes = "\u{feff}pub fn answer() -> u8 { 44 }\r\n";
	assert_eq!(std::fs::read(root.join("src/lib.rs")).unwrap(), final_bytes.as_bytes());
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		assert_eq!(
			std::fs::metadata(root.join("src/lib.rs"))
				.unwrap()
				.permissions()
				.mode() & 0o777,
			0o640
		);
	}
	// Unsupported managed operations do not fall back to the legacy writer.
	let readme = read(&client_b, "README.md").await;
	let unsupported = client_b
		.call(methods::WRITE_WORKSPACE_FILE, save(&readme, "bypass\n"))
		.await
		.unwrap_err();
	assert!(
		unsupported
			.to_string()
			.contains("exact Rust replacements only"),
		"{unsupported}"
	);
	assert_eq!(std::fs::read(root.join("README.md")).unwrap(), b"hello\n");
	let invalid = client_b
		.call(
			methods::WRITE_WORKSPACE_FILE,
			save(&read(&client_b, "src/lib.rs").await, "pub fn broken(\n"),
		)
		.await;
	let invalid = invalid.unwrap_err();
	assert!(invalid.to_string().contains("Rust parse error"), "{invalid}");
	assert_eq!(std::fs::read(root.join("src/lib.rs")).unwrap(), final_bytes.as_bytes());
	core_a.workspace_files.shutdown().await;
	core_b.workspace_files.shutdown().await;
}
