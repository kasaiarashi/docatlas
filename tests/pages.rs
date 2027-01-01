//! Integration tests for `docatlas pages` and `docatlas coverage`.
//! Contract: docs/design/pages.md.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "docatlas-pages-test-{}-{}-{n}",
        std::process::id(),
        name
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn run_docatlas(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args(args)
        .env_remove("DOCATLAS_ROOT")
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn copy_dir_files(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_file() {
            fs::copy(&path, dst.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn fixture_pages_reproduced_byte_for_byte_with_zero_writes() {
    let tmp = temp_dir("fixture-parity");
    let pages_dir = tmp.join("api");
    let fixture_api = fixtures_dir().join("graph/api");
    let fixture_index = fixtures_dir().join("symbols.json");

    copy_dir_files(&fixture_api, &pages_dir);

    let out = run_docatlas(
        &[
            "pages",
            "--index",
            fixture_index.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert_eq!(
        stdout,
        "22 pages, 0 written, 20 need review, 0 without a symbol\n"
    );

    // Every file must still be byte-for-byte identical to the fixture.
    for entry in fs::read_dir(&fixture_api).unwrap() {
        let entry = entry.unwrap();
        let expected = fs::read(entry.path()).unwrap();
        let actual = fs::read(pages_dir.join(entry.file_name())).unwrap();
        assert_eq!(
            actual,
            expected,
            "mismatch in {}",
            entry.file_name().to_string_lossy()
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn fresh_generation_writes_all_pages_and_second_run_is_noop() {
    let tmp = temp_dir("fresh-idempotent");
    let pages_dir = tmp.join("api");
    let fixture_api = fixtures_dir().join("graph/api");
    let fixture_index = fixtures_dir().join("symbols.json");

    let first = run_docatlas(
        &[
            "pages",
            "--index",
            fixture_index.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    let first_stdout = String::from_utf8_lossy(&first.stdout);
    assert!(
        first.status.success(),
        "{first_stdout}\n{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(
        first_stdout,
        "22 pages, 22 written, 22 need review, 0 without a symbol\n"
    );

    // All fixture files exist and have the same hashes as the fixtures.
    for entry in fs::read_dir(&fixture_api).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let expected_text = fs::read_to_string(entry.path()).unwrap();
        let actual_text = fs::read_to_string(pages_dir.join(&name)).unwrap();

        let expected_hash = expected_text
            .lines()
            .find(|l| l.starts_with("hash: "))
            .unwrap();
        let actual_hash = actual_text
            .lines()
            .find(|l| l.starts_with("hash: "))
            .unwrap();
        assert_eq!(actual_hash, expected_hash, "hash mismatch for {name:?}");
        assert!(
            actual_text.contains("needs-review: true\n"),
            "fresh page must start with needs-review: true: {name:?}"
        );
    }

    // Second run writes nothing.
    let second = run_docatlas(
        &[
            "pages",
            "--index",
            fixture_index.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stdout),
        "22 pages, 0 written, 22 need review, 0 without a symbol\n"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn regeneration_keeps_notes_migrates_params_sets_needs_review_and_orphans() {
    let tmp = temp_dir("regen-lifecycle");
    let pages_dir = tmp.join("api");
    let idx_path = tmp.join("symbols.json");

    let base_json = fs::read_to_string(fixtures_dir().join("symbols.json")).unwrap();
    fs::write(&idx_path, &base_json).unwrap();

    // 1. Initial generation.
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());

    // 2. Hand-edit Atlas.Net.Client.md: clear needs-review, add notes.
    let client_path = pages_dir.join("Atlas.Net.Client.md");
    let mut client = fs::read_to_string(&client_path).unwrap();
    client = client.replacen("needs-review: true", "needs-review: false", 1);
    client = client.replacen(
        "<!-- BEGIN HUMAN: Atlas::Net::Client -->\n<!-- END HUMAN: Atlas::Net::Client -->",
        "<!-- BEGIN HUMAN: Atlas::Net::Client -->\nHand-written overview of Client.\n<!-- END HUMAN: Atlas::Net::Client -->",
        1,
    );
    client = client.replacen(
        "<!-- BEGIN HUMAN: Atlas::Net::Client::Send(const Packet&) -->\n| Parameter | Description |\n| --- | --- |\n| `packet` | |\n<!-- END HUMAN: Atlas::Net::Client::Send(const Packet&) -->",
        "<!-- BEGIN HUMAN: Atlas::Net::Client::Send(const Packet&) -->\nQueues a packet for delivery.\n\n| Parameter | Description |\n| --- | --- |\n| `packet` | The packet to send. |\n<!-- END HUMAN: Atlas::Net::Client::Send(const Packet&) -->",
        1,
    );
    client = client.replacen(
        "<!-- BEGIN HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->\n| Parameter | Description |\n| --- | --- |\n| `reason` | |\n<!-- END HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->",
        "<!-- BEGIN HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->\nCalled on the network thread when disconnected.\n\n| Parameter | Description |\n| --- | --- |\n| `reason` | Why it closed. |\n<!-- END HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->",
        1,
    );
    fs::write(&client_path, &client).unwrap();

    // Also add a non-symbol markdown file that must never be touched or counted.
    let readme_path = pages_dir.join("README.md");
    fs::write(
        &readme_path,
        "# API Overview\n\nHand-written landing page.\n",
    )
    .unwrap();

    // 3. Re-run with unchanged index: 0 written, needs-review stays false.
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "22 pages, 0 written, 21 need review, 0 without a symbol\n"
    );
    let after_noop = fs::read_to_string(&client_path).unwrap();
    assert!(after_noop.contains("needs-review: false\n"));

    // 4. Modify the symbol index:
    //    - Change Send(const Packet&) -> Send(const Packet&, int, int) with named `packet`, unnamed, named `priority`
    //    - Remove OnClosed(ErrorCode) (has note -> must move to Orphaned Symbols)
    //    - Remove ~Client() (empty) and InjectLoss(float) (empty stub table) -> must be dropped, NOT orphaned
    //    - Add Reconnect(int, bool) with named `retries` and unnamed bool
    //    - Remove top-level ATLAS_VERSION_MAJOR -> page stays on disk and reported as without a symbol
    let mut val: serde_json::Value = serde_json::from_str(&base_json).unwrap();
    let symbols = val["symbols"].as_array_mut().unwrap();
    symbols.retain(|s| s["id"] != "ATLAS_VERSION_MAJOR");

    let client_sym = symbols
        .iter_mut()
        .find(|s| s["id"] == "Atlas::Net::Client")
        .unwrap();
    let members = client_sym["members"].as_array_mut().unwrap();

    // Mutate Send(const Packet&)
    let send_m = members
        .iter_mut()
        .find(|m| m["id"] == "Atlas::Net::Client::Send(const Packet&)")
        .unwrap();
    send_m["id"] = serde_json::json!("Atlas::Net::Client::Send(const Packet&, int, int)");
    send_m["signature"] =
        serde_json::json!("bool Send(const Packet& packet, int, int priority = 0);");
    send_m["parameters"] = serde_json::json!([
        { "name": "packet", "type": "const Packet&" },
        { "name": "", "type": "int" },
        { "name": "priority", "type": "int", "default": "0" }
    ]);

    // Remove OnClosed, ~Client, InjectLoss
    members.retain(|m| {
        let id = m["id"].as_str().unwrap();
        id != "Atlas::Net::Client::OnClosed(ErrorCode)"
            && id != "Atlas::Net::Client::~Client()"
            && id != "Atlas::Net::Client::InjectLoss(float)"
    });

    // Add Reconnect
    members.push(serde_json::json!({
        "id": "Atlas::Net::Client::Reconnect(int, bool)",
        "kind": "method",
        "name": "Reconnect",
        "qualified_name": "Atlas::Net::Client::Reconnect",
        "language": "cpp",
        "module": "Net",
        "header": "atlas/net/Client.h",
        "source": { "file": "source/Net/include/atlas/net/Client.h", "line": 42 },
        "signature": "bool Reconnect(int retries, bool);",
        "audience": "public",
        "access": "public",
        "parameters": [
            { "name": "retries", "type": "int" },
            { "name": "", "type": "bool" }
        ],
        "return_type": "bool"
    }));

    fs::write(&idx_path, serde_json::to_string_pretty(&val).unwrap()).unwrap();

    // 5. Regenerate.
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert_eq!(
        stdout,
        "21 pages, 1 written, 21 need review, 1 without a symbol\n  ATLAS_VERSION_MAJOR.md\n"
    );

    // Removed top-level page stays on disk; README.md stays untouched.
    assert!(pages_dir.join("ATLAS_VERSION_MAJOR.md").is_file());
    assert_eq!(
        fs::read_to_string(&readme_path).unwrap(),
        "# API Overview\n\nHand-written landing page.\n"
    );

    let updated = fs::read_to_string(&client_path).unwrap();
    // needs-review flipped back to true.
    assert!(updated.contains("needs-review: true\n"));
    // Top-level note kept.
    assert!(updated.contains("Hand-written overview of Client."));
    // Migrated Send note keeps free text and `packet` description, adds `priority` stub, skips unnamed param.
    let expected_send_human = "\
<!-- BEGIN HUMAN: Atlas::Net::Client::Send(const Packet&, int, int) -->
Queues a packet for delivery.

| Parameter | Description |
| --- | --- |
| `packet` | The packet to send. |
| `priority` | |
<!-- END HUMAN: Atlas::Net::Client::Send(const Packet&, int, int) -->";
    assert!(
        updated.contains(expected_send_human),
        "migrated Send section mismatch:\n{updated}"
    );
    // New Reconnect method has stub only for named param `retries`.
    let expected_reconnect = "\
<!-- BEGIN HUMAN: Atlas::Net::Client::Reconnect(int, bool) -->
| Parameter | Description |
| --- | --- |
| `retries` | |
<!-- END HUMAN: Atlas::Net::Client::Reconnect(int, bool) -->";
    assert!(updated.contains(expected_reconnect));

    // OnClosed moved to Orphaned Symbols; ~Client and InjectLoss were dropped.
    let expected_orphan = "\
## Orphaned Symbols

### Atlas::Net::Client::OnClosed(ErrorCode)

<!-- BEGIN HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->
Called on the network thread when disconnected.

| Parameter | Description |
| --- | --- |
| `reason` | Why it closed. |
<!-- END HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->";
    assert!(
        updated.contains(expected_orphan),
        "orphan section mismatch:\n{updated}"
    );
    assert!(!updated.contains("~Client()"));
    assert!(!updated.contains("InjectLoss(float)"));

    // 6. Second run after mutation is a no-op and keeps needs-review: true.
    let out2 = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out2.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out2.stdout),
        "21 pages, 0 written, 21 need review, 1 without a symbol\n  ATLAS_VERSION_MAJOR.md\n"
    );

    // 7. Flip needs-review to false, then change only a header comment -> needs-review becomes true again.
    let reviewed = updated.replacen("needs-review: true", "needs-review: false", 1);
    fs::write(&client_path, &reviewed).unwrap();
    val["symbols"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|s| s["id"] == "Atlas::Net::Client")
        .unwrap()["comment"] = serde_json::json!("Updated header comment.");
    fs::write(&idx_path, serde_json::to_string_pretty(&val).unwrap()).unwrap();

    let out3 = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out3.status.success());
    assert!(fs::read_to_string(&client_path)
        .unwrap()
        .contains("needs-review: true\n"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn orphan_joins_older_orphan_with_same_id_and_preserves_order() {
    let tmp = temp_dir("orphan-join");
    let pages_dir = tmp.join("api");
    let idx_path = tmp.join("symbols.json");

    let idx_with_member = serde_json::json!({
        "schema_version": 1,
        "generator": "docatlas",
        "files": [{ "path": "a.h", "language": "cpp", "module": "Core" }],
        "symbols": [{
            "id": "Foo",
            "kind": "class",
            "name": "Foo",
            "qualified_name": "Foo",
            "language": "cpp",
            "module": "Core",
            "header": "a.h",
            "source": { "file": "a.h", "line": 1 },
            "signature": "class Foo",
            "audience": "public",
            "access": "public",
            "members": [{
                "id": "Foo::Bar()",
                "kind": "method",
                "name": "Bar",
                "qualified_name": "Foo::Bar",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 2 },
                "signature": "void Bar();",
                "audience": "public",
                "access": "public"
            }]
        }]
    });
    fs::write(
        &idx_path,
        serde_json::to_string_pretty(&idx_with_member).unwrap(),
    )
    .unwrap();

    // Generate, then seed an existing orphan for Foo::Old() AND Foo::Bar() plus a new note for Foo::Bar().
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());

    let foo_path = pages_dir.join("Foo.md");
    let mut text = fs::read_to_string(&foo_path).unwrap();
    text = text.replacen(
        "<!-- BEGIN HUMAN: Foo::Bar() -->\n<!-- END HUMAN: Foo::Bar() -->",
        "<!-- BEGIN HUMAN: Foo::Bar() -->\nSecond note for Bar.\n<!-- END HUMAN: Foo::Bar() -->",
        1,
    );
    text.push_str(
        "\n## Orphaned Symbols\n\n\
         ### Foo::Old()\n\n\
         <!-- BEGIN HUMAN: Foo::Old() -->\nOlder orphan.\n<!-- END HUMAN: Foo::Old() -->\n\n\
         ### Foo::Bar()\n\n\
         <!-- BEGIN HUMAN: Foo::Bar() -->\nFirst note for Bar.\n<!-- END HUMAN: Foo::Bar() -->\n",
    );
    fs::write(&foo_path, &text).unwrap();

    // Remove Foo::Bar() so it becomes orphaned too (and Foo has no members left -> two blank lines before Orphaned Symbols).
    let mut idx_without = idx_with_member.clone();
    idx_without["symbols"][0]["members"] = serde_json::json!([]);
    fs::write(
        &idx_path,
        serde_json::to_string_pretty(&idx_without).unwrap(),
    )
    .unwrap();

    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());

    let result = fs::read_to_string(&foo_path).unwrap();
    // Without members, two empty lines stand before ## Orphaned Symbols.
    assert!(
        result.contains("<!-- END HUMAN: Foo -->\n\n\n## Orphaned Symbols\n\n"),
        "expected two blank lines before Orphaned Symbols:\n{result}"
    );
    // Order preserved: Foo::Old() before Foo::Bar(), and Foo::Bar()'s two notes joined with an empty line.
    let old_pos = result.find("### Foo::Old()").unwrap();
    let bar_pos = result.find("### Foo::Bar()").unwrap();
    assert!(old_pos < bar_pos);
    assert!(result.contains("First note for Bar.\n\nSecond note for Bar."));

    // When Foo::Bar() returns, orphan does NOT move back by itself.
    fs::write(
        &idx_path,
        serde_json::to_string_pretty(&idx_with_member).unwrap(),
    )
    .unwrap();
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());
    let returned = fs::read_to_string(&foo_path).unwrap();
    assert!(returned.contains("## Member Documentation\n\n### Foo::Bar()\n\n<!-- BEGIN HUMAN: Foo::Bar() -->\n<!-- END HUMAN: Foo::Bar() -->\n\n## Orphaned Symbols"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn crlf_files_preserve_crlf_and_stay_idempotent() {
    let tmp = temp_dir("crlf");
    let pages_dir = tmp.join("api");
    let idx_path = tmp.join("symbols.json");

    let base_json = fs::read_to_string(fixtures_dir().join("symbols.json")).unwrap();
    fs::write(&idx_path, &base_json).unwrap();

    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());

    // Convert ATLAS_CHECK.md to CRLF.
    let check_path = pages_dir.join("ATLAS_CHECK.md");
    let lf = fs::read_to_string(&check_path).unwrap();
    assert!(!lf.contains("\r\n"));
    let crlf = lf.replace('\n', "\r\n");
    fs::write(&check_path, crlf.as_bytes()).unwrap();

    // Re-run: must write 0 files and keep CRLF.
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "22 pages, 0 written, 22 need review, 0 without a symbol\n"
    );
    assert_eq!(fs::read_to_string(&check_path).unwrap(), crlf);

    // Update ATLAS_CHECK comment -> file rewritten, still CRLF.
    let mut val: serde_json::Value = serde_json::from_str(&base_json).unwrap();
    val["symbols"][0]["comment"] = serde_json::json!("Updated CRLF comment.");
    fs::write(&idx_path, serde_json::to_string_pretty(&val).unwrap()).unwrap();

    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "22 pages, 1 written, 22 need review, 0 without a symbol\n"
    );
    let updated = fs::read_to_string(&check_path).unwrap();
    assert!(updated.contains("\r\n"));
    assert!(updated.contains("Updated CRLF comment.\r\n"));
    assert!(!updated.replace("\r\n", "").contains('\n'));

    // Next run writes 0 files.
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "22 pages, 0 written, 22 need review, 0 without a symbol\n"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn audience_filter_and_nested_type_visibility() {
    let tmp = temp_dir("audience");
    let pub_dir = tmp.join("public");
    let all_dir = tmp.join("all");
    let fixture_index = fixtures_dir().join("symbols.json");

    // 1. --audience public on fixture index: omits PacketHeader (internal) and internal members.
    let out = run_docatlas(
        &[
            "pages",
            "--index",
            fixture_index.to_str().unwrap(),
            "--out",
            pub_dir.to_str().unwrap(),
            "--audience",
            "public",
        ],
        &tmp,
    );
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "21 pages, 21 written, 21 need review, 0 without a symbol\n"
    );
    assert!(!pub_dir.join("Atlas.Net.PacketHeader.md").exists());

    let client = fs::read_to_string(pub_dir.join("Atlas.Net.Client.md")).unwrap();
    assert!(!client.contains("InjectLoss"));
    let lerp = fs::read_to_string(pub_dir.join("Atlas.Math.Lerp.md")).unwrap();
    assert!(!lerp.contains("template <typename T>"));

    // 2. Nested type visibility rules in all-levels run:
    //    Public Outer has PublicNested and InternalNested -> Outer links only to PublicNested.
    //    Internal InnerOuter has PublicChild and InternalChild -> InnerOuter links to both.
    let idx = serde_json::json!({
        "schema_version": 1,
        "generator": "docatlas",
        "files": [{ "path": "a.h", "language": "cpp", "module": "Core" }],
        "symbols": [
            {
                "id": "InternalOuter",
                "kind": "class",
                "name": "InternalOuter",
                "qualified_name": "InternalOuter",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 10 },
                "signature": "class InternalOuter",
                "audience": "internal",
                "access": "public"
            },
            {
                "id": "InternalOuter::InternalChild",
                "kind": "struct",
                "name": "InternalChild",
                "qualified_name": "InternalOuter::InternalChild",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 12 },
                "signature": "struct InternalChild",
                "audience": "internal",
                "access": "public",
                "enclosing_type": "InternalOuter"
            },
            {
                "id": "InternalOuter::PublicChild",
                "kind": "struct",
                "name": "PublicChild",
                "qualified_name": "InternalOuter::PublicChild",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 11 },
                "signature": "struct PublicChild",
                "audience": "public",
                "access": "public",
                "enclosing_type": "InternalOuter"
            },
            {
                "id": "PublicOuter",
                "kind": "class",
                "name": "PublicOuter",
                "qualified_name": "PublicOuter",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 1 },
                "signature": "class PublicOuter",
                "audience": "public",
                "access": "public"
            },
            {
                "id": "PublicOuter::InternalNested",
                "kind": "struct",
                "name": "InternalNested",
                "qualified_name": "PublicOuter::InternalNested",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 3 },
                "signature": "struct InternalNested",
                "audience": "internal",
                "access": "public",
                "enclosing_type": "PublicOuter"
            },
            {
                "id": "PublicOuter::PublicNested",
                "kind": "struct",
                "name": "PublicNested",
                "qualified_name": "PublicOuter::PublicNested",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 2 },
                "signature": "struct PublicNested",
                "audience": "public",
                "access": "public",
                "enclosing_type": "PublicOuter"
            }
        ]
    });
    let idx_path = tmp.join("nested.json");
    fs::write(&idx_path, serde_json::to_string_pretty(&idx).unwrap()).unwrap();

    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            all_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());

    let pub_outer = fs::read_to_string(all_dir.join("PublicOuter.md")).unwrap();
    assert!(pub_outer.contains("[`PublicNested`](PublicOuter.PublicNested.md)"));
    assert!(!pub_outer.contains("InternalNested"));

    let int_outer = fs::read_to_string(all_dir.join("InternalOuter.md")).unwrap();
    assert!(int_outer.contains("[`PublicChild`](InternalOuter.PublicChild.md)"));
    assert!(int_outer.contains("[`InternalChild`](InternalOuter.InternalChild.md)"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn member_from_different_header_emits_header_line() {
    let tmp = temp_dir("multi-header");
    let pages_dir = tmp.join("api");
    let idx_path = tmp.join("symbols.json");

    let idx = serde_json::json!({
        "schema_version": 1,
        "generator": "docatlas",
        "files": [
            { "path": "a.h", "language": "cpp", "module": "Math" },
            { "path": "b.h", "language": "cpp", "module": "Math" }
        ],
        "symbols": [{
            "id": "Math::Add",
            "kind": "function_group",
            "name": "Add",
            "qualified_name": "Math::Add",
            "language": "cpp",
            "module": "Math",
            "header": "a.h",
            "source": { "file": "a.h", "line": 1 },
            "signature": "int Add(int a, int b);",
            "audience": "public",
            "access": "public",
            "members": [
                {
                    "id": "Math::Add(int, int)",
                    "kind": "function",
                    "name": "Add",
                    "qualified_name": "Math::Add",
                    "language": "cpp",
                    "module": "Math",
                    "header": "a.h",
                    "source": { "file": "a.h", "line": 1 },
                    "signature": "int Add(int a, int b);",
                    "audience": "public",
                    "access": "public"
                },
                {
                    "id": "Math::Add(float, float)",
                    "kind": "function",
                    "name": "Add",
                    "qualified_name": "Math::Add",
                    "language": "cpp",
                    "module": "Math",
                    "header": "b.h",
                    "source": { "file": "b.h", "line": 1 },
                    "signature": "float Add(float a, float b);",
                    "comment": "Adds two floats.",
                    "audience": "public",
                    "access": "public"
                }
            ]
        }]
    });
    fs::write(&idx_path, serde_json::to_string_pretty(&idx).unwrap()).unwrap();

    let out = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(out.status.success());

    let content = fs::read_to_string(pages_dir.join("Math.Add.md")).unwrap();
    assert!(content.contains("Header: `b.h`\n\nAdds two floats."));
    assert!(!content.contains("Header: `a.h`"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn coverage_command_supports_all_options_and_exit_codes() {
    let tmp = temp_dir("coverage");
    let fixture_index = fixtures_dir().join("symbols.json");
    let fixture_api = fixtures_dir().join("graph/api");

    // 1. Default summary.
    let out = run_docatlas(
        &[
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            fixture_api.to_str().unwrap(),
        ],
        &tmp,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("Documentation coverage:"));
    assert!(stdout.contains("With a source comment:"));
    assert!(stdout.contains("With a human note:"));
    assert!(stdout.contains("With a comment or a note:"));
    assert!(stdout.contains("With none:"));
    assert!(stdout.contains("Undocumented symbols ("));

    // 2. --fail-on-undocumented exits 1 when notes are missing.
    let out_fail = run_docatlas(
        &[
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            fixture_api.to_str().unwrap(),
            "--fail-on-undocumented",
        ],
        &tmp,
    );
    assert_eq!(out_fail.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out_fail.stderr).contains("symbol(s) undocumented"));

    // 3. --by-module prints tab-separated module table.
    let out_mod = run_docatlas(
        &[
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            fixture_api.to_str().unwrap(),
            "--by-module",
        ],
        &tmp,
    );
    assert!(out_mod.status.success());
    let mod_stdout = String::from_utf8_lossy(&out_mod.stdout);
    assert!(mod_stdout.contains("module\tsymbols\tcomment\tnote\tnone\n"));
    assert!(mod_stdout.contains("\nCore\t"));
    assert!(mod_stdout.contains("\nMath\t"));
    assert!(mod_stdout.contains("\nNet\t"));
    assert!(mod_stdout.contains("\ntools\t"));
    // When --by-module is set, the undocumented list is omitted from the summary.
    assert!(!mod_stdout.contains("Undocumented symbols ("));

    // 4. --list-missing prints tab-separated kind, id, header for symbols with neither comment nor note.
    let out_missing = run_docatlas(
        &[
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            fixture_api.to_str().unwrap(),
            "--list-missing",
        ],
        &tmp,
    );
    assert!(out_missing.status.success());
    let missing_stdout = String::from_utf8_lossy(&out_missing.stdout);
    assert!(!missing_stdout.contains("Documentation coverage:"));
    // ATLAS_VERSION_MAJOR has neither comment nor note.
    assert!(missing_stdout.contains("macro\tATLAS_VERSION_MAJOR\tatlas/core/Assert.h\n"));
    // Atlas::Math::Lerp has a note AND an overload with a comment -> NOT missing.
    assert!(!missing_stdout.contains("\tAtlas::Math::Lerp\t"));
    // Atlas::Net::Client has both comment and note -> NOT missing.
    assert!(!missing_stdout.contains("\tAtlas::Net::Client\t"));
    // Every line has exactly 3 tab-separated columns.
    for line in missing_stdout.lines() {
        assert_eq!(line.split('\t').count(), 3, "bad missing line: {line}");
    }

    // 5. --module filters and rejects unknown module names.
    let out_net = run_docatlas(
        &[
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            fixture_api.to_str().unwrap(),
            "--module",
            "Net",
            "--by-module",
        ],
        &tmp,
    );
    assert!(out_net.status.success());
    let net_stdout = String::from_utf8_lossy(&out_net.stdout);
    assert!(net_stdout.contains("\nNet\t"));
    assert!(!net_stdout.contains("\nCore\t"));

    let out_unknown = run_docatlas(
        &[
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            fixture_api.to_str().unwrap(),
            "--module",
            "DoesNotExist",
        ],
        &tmp,
    );
    assert_eq!(out_unknown.status.code(), Some(1));

    // 6. Empty index has 100.0% coverage and passes --fail-on-undocumented.
    let empty_idx = tmp.join("empty.json");
    fs::write(
        &empty_idx,
        r#"{"schema_version":1,"generator":"docatlas","files":[],"symbols":[]}"#,
    )
    .unwrap();
    let out_empty = run_docatlas(
        &[
            "coverage",
            "--index",
            empty_idx.to_str().unwrap(),
            "--pages",
            tmp.to_str().unwrap(),
            "--fail-on-undocumented",
        ],
        &tmp,
    );
    assert!(out_empty.status.success());
    assert!(
        String::from_utf8_lossy(&out_empty.stdout).contains("100.0% (0 of 0 symbols documented)")
    );

    // 7. Fully documented index passes --fail-on-undocumented with exit 0.
    let one_idx = tmp.join("one.json");
    let one_pages = tmp.join("one-pages");
    fs::write(
        &one_idx,
        serde_json::to_string_pretty(&serde_json::json!({
            "schema_version": 1,
            "generator": "docatlas",
            "files": [{ "path": "a.h", "language": "cpp", "module": "Core" }],
            "symbols": [{
                "id": "Solo",
                "kind": "struct",
                "name": "Solo",
                "qualified_name": "Solo",
                "language": "cpp",
                "module": "Core",
                "header": "a.h",
                "source": { "file": "a.h", "line": 1 },
                "signature": "struct Solo",
                "audience": "public",
                "access": "public"
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(run_docatlas(
        &[
            "pages",
            "--index",
            one_idx.to_str().unwrap(),
            "--out",
            one_pages.to_str().unwrap(),
        ],
        &tmp,
    )
    .status
    .success());
    let solo_path = one_pages.join("Solo.md");
    let solo = fs::read_to_string(&solo_path).unwrap().replacen(
        "<!-- BEGIN HUMAN: Solo -->\n<!-- END HUMAN: Solo -->",
        "<!-- BEGIN HUMAN: Solo -->\nDocumented!\n<!-- END HUMAN: Solo -->",
        1,
    );
    fs::write(&solo_path, solo).unwrap();

    let out_full = run_docatlas(
        &[
            "coverage",
            "--index",
            one_idx.to_str().unwrap(),
            "--pages",
            one_pages.to_str().unwrap(),
            "--fail-on-undocumented",
        ],
        &tmp,
    );
    assert!(out_full.status.success());
    assert!(
        String::from_utf8_lossy(&out_full.stdout).contains("100.0% (1 of 1 symbols documented)")
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn pages_and_coverage_ignore_docatlas_root_env() {
    let tmp = temp_dir("ignore-root");
    let pages_dir = tmp.join("api");
    let fixture_index = fixtures_dir().join("symbols.json");

    let out = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "pages",
            "--index",
            fixture_index.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ])
        .env("DOCATLAS_ROOT", "/definitely/does/not/exist")
        .current_dir(&tmp)
        .output()
        .unwrap();
    assert!(out.status.success());

    let cov = Command::new(env!("CARGO_BIN_EXE_docatlas"))
        .args([
            "coverage",
            "--index",
            fixture_index.to_str().unwrap(),
            "--pages",
            pages_dir.to_str().unwrap(),
        ])
        .env("DOCATLAS_ROOT", "/definitely/does/not/exist")
        .current_dir(&tmp)
        .output()
        .unwrap();
    assert!(cov.status.success());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn cpp_and_csharp_colliding_page_names_write_two_pages_and_keep_notes() {
    let tmp = temp_dir("cpp-csharp-collision");
    let pages_dir = tmp.join("api");
    let idx_path = tmp.join("symbols.json");

    // Acme::Widget (C++) and Acme.Widget (C#) both normalize to stem `Acme.Widget`,
    // while Acme::OnlyCpp (C++) does not collide and keeps its existing plain file name.
    let index = serde_json::json!({
        "schema_version": 1,
        "generator": "docatlas",
        "files": [
            { "path": "src/OnlyCpp.h", "language": "cpp", "module": "Core", "imports": [] },
            { "path": "src/Widget.cs", "language": "csharp", "module": "Tools", "imports": [] },
            { "path": "src/Widget.h", "language": "cpp", "module": "Core", "imports": [] }
        ],
        "symbols": [
            {
                "id": "Acme.Widget",
                "kind": "class",
                "name": "Widget",
                "qualified_name": "Acme.Widget",
                "language": "csharp",
                "module": "Tools",
                "header": "Widget.cs",
                "source": { "file": "src/Widget.cs", "line": 3 },
                "signature": "public class Widget",
                "comment": "C# widget helper.",
                "audience": "public",
                "access": "public"
            },
            {
                "id": "Acme::OnlyCpp",
                "kind": "struct",
                "name": "OnlyCpp",
                "qualified_name": "Acme::OnlyCpp",
                "language": "cpp",
                "module": "Core",
                "header": "OnlyCpp.h",
                "source": { "file": "src/OnlyCpp.h", "line": 1 },
                "signature": "struct OnlyCpp",
                "audience": "public",
                "access": "public"
            },
            {
                "id": "Acme::Widget",
                "kind": "class",
                "name": "Widget",
                "qualified_name": "Acme::Widget",
                "language": "cpp",
                "module": "Core",
                "header": "Widget.h",
                "source": { "file": "src/Widget.h", "line": 3 },
                "signature": "class Widget",
                "comment": "C++ runtime widget.",
                "audience": "public",
                "access": "public"
            }
        ]
    });
    fs::write(&idx_path, serde_json::to_string_pretty(&index).unwrap()).unwrap();

    // First run writes 3 distinct pages.
    let first = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(
        first.status.success(),
        "first pages run failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&first.stdout),
        "3 pages, 3 written, 3 need review, 0 without a symbol\n"
    );

    let mut files: Vec<String> = fs::read_dir(&pages_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files.len(), 3, "expected 3 distinct files: {files:?}");
    assert!(
        files.contains(&"Acme.OnlyCpp.md".to_string()),
        "existing non-colliding C++ page name must stay unchanged: {files:?}"
    );
    assert!(
        !files.contains(&"Acme.Widget.md".to_string()),
        "colliding stem must be disambiguated with hash suffixes: {files:?}"
    );

    let widget_files: Vec<&String> = files
        .iter()
        .filter(|f| f.starts_with("Acme.Widget-"))
        .collect();
    assert_eq!(widget_files.len(), 2, "expected two hashed Widget pages");

    // Identify which page is C++ and which is C#, add human notes to both, mark reviewed.
    let mut cpp_file = None;
    let mut cs_file = None;
    for fname in &widget_files {
        let path = pages_dir.join(fname);
        let text = fs::read_to_string(&path).unwrap();
        if text.contains("symbol: Acme::Widget\n") {
            let edited = text
                .replacen("needs-review: true", "needs-review: false", 1)
                .replacen(
                    "<!-- BEGIN HUMAN: Acme::Widget -->\n<!-- END HUMAN: Acme::Widget -->",
                    "<!-- BEGIN HUMAN: Acme::Widget -->\nHuman note for C++ Widget.\n<!-- END HUMAN: Acme::Widget -->",
                    1,
                );
            fs::write(&path, edited).unwrap();
            cpp_file = Some((*fname).clone());
        } else if text.contains("symbol: Acme.Widget\n") {
            let edited = text
                .replacen("needs-review: true", "needs-review: false", 1)
                .replacen(
                    "<!-- BEGIN HUMAN: Acme.Widget -->\n<!-- END HUMAN: Acme.Widget -->",
                    "<!-- BEGIN HUMAN: Acme.Widget -->\nHuman note for C# Widget.\n<!-- END HUMAN: Acme.Widget -->",
                    1,
                );
            fs::write(&path, edited).unwrap();
            cs_file = Some((*fname).clone());
        }
    }
    let cpp_file = cpp_file.expect("missing C++ Widget page");
    let cs_file = cs_file.expect("missing C# Widget page");
    assert_ne!(cpp_file, cs_file);

    // Second run with unchanged index: 0 written, same file names, notes preserved.
    let second = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stdout),
        "3 pages, 0 written, 1 need review, 0 without a symbol\n"
    );

    let mut files_after: Vec<String> = fs::read_dir(&pages_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files_after.sort();
    assert_eq!(files_after, files);

    let cpp_after = fs::read_to_string(pages_dir.join(&cpp_file)).unwrap();
    let cs_after = fs::read_to_string(pages_dir.join(&cs_file)).unwrap();
    assert!(cpp_after.contains("Human note for C++ Widget."));
    assert!(cpp_after.contains("needs-review: false"));
    assert!(cs_after.contains("Human note for C# Widget."));
    assert!(cs_after.contains("needs-review: false"));

    // Update comments on both symbols -> both regenerate in place, keep their file names and notes.
    let mut updated = index.clone();
    updated["symbols"][0]["comment"] = serde_json::json!("C# widget helper v2.");
    updated["symbols"][2]["comment"] = serde_json::json!("C++ runtime widget v2.");
    fs::write(&idx_path, serde_json::to_string_pretty(&updated).unwrap()).unwrap();

    let third = run_docatlas(
        &[
            "pages",
            "--index",
            idx_path.to_str().unwrap(),
            "--out",
            pages_dir.to_str().unwrap(),
        ],
        &tmp,
    );
    assert!(third.status.success());
    assert_eq!(
        String::from_utf8_lossy(&third.stdout),
        "3 pages, 2 written, 3 need review, 0 without a symbol\n"
    );

    let cpp_v2 = fs::read_to_string(pages_dir.join(&cpp_file)).unwrap();
    let cs_v2 = fs::read_to_string(pages_dir.join(&cs_file)).unwrap();
    assert!(cpp_v2.contains("C++ runtime widget v2."));
    assert!(cpp_v2.contains("Human note for C++ Widget."));
    assert!(cs_v2.contains("C# widget helper v2."));
    assert!(cs_v2.contains("Human note for C# Widget."));

    let _ = fs::remove_dir_all(&tmp);
}
