//! Parse-counter acceptance contract (plan Kate Phase K0).
//!
//! Runs as its own integration-test binary so the global parse counters are
//! not raced by the parallel in-crate unit tests (which also parse). All
//! scenarios live in one `#[test]` to keep the binary single-threaded.

use photonix_core::{LanguageHint, TsInputEdit, TsPoint};
use photonix_syntax::HighlightWorker;
use ropey::Rope;

fn rust_code() -> String {
    (0..200)
        .map(|i| format!("fn f{i}() {{ let s = \"v{i}\"; }}\n"))
        .collect()
}

#[test]
fn session_parse_counter_contract() {
    photonix_syntax::perf::reset_parse_counters();
    let worker = HighlightWorker::global();
    let code = rust_code();
    let rope = Rope::from_str(&code);
    const DOC: u64 = 0xC0FF_EE01;

    // 1) Attach = exactly one full parse.
    let attached = worker
        .session_attach(DOC, LanguageHint::Rust, None, rope.clone(), 1, 1)
        .recv()
        .expect("attach reply")
        .2;
    assert!(!attached.is_empty(), "rust session should highlight");
    assert_eq!(
        photonix_syntax::perf::take_parse_counts(),
        (1, 0),
        "attach must be one full parse"
    );

    // 2) Styled-through second pass over the unchanged document = zero parses,
    //    identical spans.
    let second = worker
        .session_apply(
            DOC,
            LanguageHint::Rust,
            None,
            rope.clone(),
            Vec::new(),
            false,
            1,
            2,
        )
        .recv()
        .expect("second-pass reply")
        .2;
    assert_eq!(
        photonix_syntax::perf::take_parse_counts(),
        (0, 0),
        "styled-through second pass must not parse"
    );
    assert_eq!(second.len(), attached.len());
    for (a, b) in second.iter().zip(attached.iter()) {
        assert_eq!(a.start, b.start);
        assert_eq!(a.end, b.end);
    }

    // 3) One edit round-trip = exactly one incremental parse.
    let insert_byte = code.find("f100").expect("anchor");
    let mut edited = code.clone();
    edited.insert_str(insert_byte, "// x\n");
    let edited_rope = Rope::from_str(&edited);
    let row = rope.byte_to_line(insert_byte);
    let start_pt = TsPoint {
        row: row as u32,
        col: (insert_byte - rope.line_to_byte(row)) as u32,
    };
    let new_end = insert_byte + "// x\n".len();
    let end_row = edited_rope.byte_to_line(new_end);
    let end_pt = TsPoint {
        row: end_row as u32,
        col: (new_end - edited_rope.line_to_byte(end_row)) as u32,
    };
    let edits = vec![TsInputEdit {
        start_byte: insert_byte,
        old_end_byte: insert_byte,
        new_end_byte: new_end,
        start_point: start_pt,
        old_end_point: start_pt,
        new_end_point: end_pt,
    }];
    let spans = worker
        .session_apply(
            DOC,
            LanguageHint::Rust,
            None,
            edited_rope,
            edits,
            false,
            2,
            3,
        )
        .recv()
        .expect("edited apply reply")
        .2;
    assert!(!spans.is_empty());
    assert_eq!(
        photonix_syntax::perf::take_parse_counts(),
        (0, 1),
        "one edit = exactly one incremental parse"
    );

    worker.session_drop(DOC);
}
