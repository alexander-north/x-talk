use super::*;

fn dict(index: &mut history::Index, id: &str, source: &str, time: &str, text: &str) {
    let mut e = Entry::new(id.into(), source, "Synthetic title".into(), None, 0., 0);
    e.created = time.into();
    e.transcript = Some(text.into());
    index.docs.insert(id.into(), history::Doc::dictation(e));
}
const TIME: &str = "2026-06-01T10:00:00Z";

#[test]
fn batch_reconstructs_exact_turns_and_isolates_item_failures() {
    let long = "🦊é中".repeat(5000);
    let mut turns = vec![("A", "introduction"), ("B", long.as_str())];
    turns.extend([("A", "more"); 75]);
    let mut idx = index_of(vec![meeting("Fixture", None, &turns)]);
    let d = idx.docs.values().next().unwrap();
    let mut next = json!({"id":d.id,"revision":d.revision,"turn":"t1"});
    dict(&mut idx, "short", "microphone", TIME, "Hi!");
    let short = json!({"id":"short","revision":1});
    let request = json!({"items":[next,short,{"id":"short","revision":2},{"id":"unknown","revision":1},{"id":"short","revision":1,"field":"original"},short],"max_chars":13});
    let batch = query::run(&mut idx, "read_history_batch", &request).unwrap();
    let items = &batch["items"];
    assert_eq!(items[0]["status"], "partial");
    assert_eq!(items[0]["next_offset"], 7);
    assert_eq!(items[1]["status"], "complete");
    assert_eq!(items[2]["status"], "stale");
    assert_eq!(items[3]["status"], "unavailable");
    assert_eq!(items[4]["status"], "field_turn_or_offset_unavailable");
    assert_eq!(items[1], items[5]);
    let mut text = items[0]["parts"][0]["text"].as_str().unwrap().to_string();
    next["offset"] = items[0]["next_offset"].clone();
    let mut ids = vec![];
    loop {
        let single = query::run(&mut idx, "read_history", &next).unwrap();
        let result = query::run(&mut idx, "read_history_batch", &json!({"items":[next]})).unwrap();
        let item = &result["items"][0];
        assert_eq!(item["parts"], single["parts"]);
        assert_eq!(item["next_offset"], single["next_offset"]);
        for p in item["parts"].as_array().unwrap() {
            if p["turn"]["id"] == "t1" {
                text.push_str(p["text"].as_str().unwrap());
                assert_eq!(p["turn"]["speaker_id"], "B");
            } else {
                ids.push(p["turn"]["id"].clone())
            }
        }
        if item["next_offset"].is_null() {
            break;
        }
        next["offset"] = item["next_offset"].clone();
    }
    assert_eq!(text, long);
    assert_eq!(
        ids,
        (2..77).map(|i| json!(format!("t{i}"))).collect::<Vec<_>>()
    );
    let tiny = query::run(
        &mut idx,
        "read_history_batch",
        &json!({"items":[short,short],"max_chars":3}),
    )
    .unwrap();
    assert_eq!(tiny["items"][1]["status"], "deferred");
    for args in [
        json!({"items":[]}),
        json!({"items":vec![short;26]}),
        json!({"items":[{"id":"a"}]}),
        json!({"items":[{"id":"a","revision":0,"bad":true}]}),
    ] {
        assert!(check(&tools()[3]["inputSchema"], &args, "").is_err())
    }
}

#[test]
fn synthetic_day_and_actual_wire_size() {
    let (dir, db) = history(&[]);
    let host = access::Host::new(dir.path());
    host.db()
        .unwrap()
        .execute_batch("INSERT INTO grants VALUES('test','test','test',1,0)")
        .unwrap();
    let mut index = history::Index::default();
    for i in 0..72 {
        add(
            &db,
            &i.to_string(),
            "Example",
            "Synthetic text for a short dictation.",
        )
    }
    let mut send = |name: &str, args: Value| {
        let reply = dispatch(
            &json!({"method":"tools/call","id":1,"params":{"name":name,"arguments":args}}),
            &mut index,
            dir.path(),
            "test",
        );
        assert!(reply.to_string().len() < 512 * 1024);
        assert_ne!(reply["result"]["isError"], true);
        reply["result"]["structuredContent"].clone()
    };
    let mut items = vec![];
    let mut page = json!({"limit":50});
    loop {
        let result = send("search_history", page.clone());
        for d in result["results"].as_array().unwrap() {
            items.push(json!({"id":d["id"],"revision":d["revision"]}));
        }
        if result["next_cursor"].is_null() {
            break;
        }
        page["cursor"] = result["next_cursor"].clone();
    }
    assert_eq!(items.len(), 72);
    let mut calls = 0;
    for group in items.chunks(25) {
        let r = send("read_history_batch", json!({"items":group}));
        calls += 1;
        for (i, item) in r["items"].as_array().unwrap().iter().enumerate() {
            assert_eq!(item["status"], "complete");
            let single = send("read_history", group[i].clone());
            assert_eq!(single["parts"], item["parts"]);
        }
    }
    println!(
        "synthetic day: {} individual calls vs {calls} batches",
        items.len()
    );
    assert_eq!(calls, 3);
    let escaped = "狐\u{1}\"\\🦊".repeat(3000);
    for i in 0..50 {
        add(&db, &format!("large{i}"), "Example", &escaped)
    }
    let r = send(
        "read_history_batch",
        json!({"max_chars":48000,"items":(0..25).map(|i|json!({"id":format!("large{i}"),"revision":1})).collect::<Vec<_>>()}),
    );
    assert_eq!(r["items"].as_array().unwrap().len(), 25);
    assert!(r["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["status"] == "deferred"));
    let r = send(
        "search_history",
        json!({"limit":50,"excerpt_chars":4000,"phrase":"狐"}),
    );
    assert_eq!(r["matches"], 50);
    let n = r["results"].as_array().unwrap().len();
    assert!((1..50).contains(&n));
    let rest = send(
        "search_history",
        json!({"cursor":r["next_cursor"],"limit":50,"phrase":"狐","excerpt_chars":15}),
    );
    assert_eq!(rest["results"].as_array().unwrap().len() + n, 50);
    assert_ne!(rest["results"][0]["id"], r["results"][n - 1]["id"]);
}

#[test]
fn precise_evidence_is_independent_of_excerpt_size() {
    let text = format!(
        "…🙂 Orchard fence. {} «🐳 purple, lantern!»",
        "other ".repeat(140)
    );
    let mut idx = history::Index::default();
    dict(&mut idx, "a", "microphone", TIME, &text);
    dict(&mut idx, "b", "microphone", TIME, "…🙂 purple, lantern!");
    let mut args = json!({"phrase":"purple lantern","topic":"orchard fence","excerpt_chars":4});
    let result = search(&mut idx, args.clone());
    let m = &result["results"][0]["match"];
    assert_eq!(m["text"], "purp");
    assert_eq!(m["reason"], "keyword");
    assert_eq!(m["phrase"]["in_excerpt"], false);
    assert_eq!(m["truncated_before"], true);
    assert_eq!(m["truncated_after"], true);
    assert_eq!(m["keywords"][0]["in_excerpt"], false);
    assert_eq!(m["keywords"][0]["start"], 3);
    assert_eq!(result["fallback_reason"], "model_unavailable");
    args["excerpt_chars"] = json!(4000);
    let full = search(&mut idx, args);
    assert_eq!(full["matches"], result["matches"]);
    assert_eq!(full["results"][0]["match"]["text"], text);
    let first = search(
        &mut idx,
        json!({"phrase":"purple lantern","limit":1,"excerpt_chars":18}),
    );
    let m = &first["results"][0]["match"];
    assert_eq!(m["reason"], "phrase");
    assert_eq!(m["phrase"]["in_excerpt"], true);
    assert_eq!(m["truncated_after"], false);
    let second = search(
        &mut idx,
        json!({"phrase":"purple lantern","limit":2,"cursor":first["next_cursor"]}),
    );
    assert_eq!(
        second["results"][0]["match"]["text"],
        "…🙂 purple, lantern!"
    );
    assert_eq!(second["results"][0]["match"]["start"], 0);
    assert!(second["next_cursor"].is_null());
}

fn check_topic_paging(model: Option<model::Model>) {
    let mut meeting = meeting(
        "Weekly planning",
        None,
        &[
            ("A", &"the next chapter is due on Friday ".repeat(180)),
            (
                "B",
                "push the work to a local branch then check the remote repository",
            ),
        ],
    );
    meeting.id = "long".into();
    let mut index = index_of(vec![meeting]);
    index.model = model;
    dict(
        &mut index,
        "short",
        "microphone",
        TIME,
        "Remote work for engineers with flexible hours",
    );
    for n in 0..8 {
        dict(
            &mut index,
            &format!("tie{n}"),
            "microphone",
            TIME,
            "work with the new version of the remote controller",
        );
    }
    let all = search(&mut index, json!({"topic":"remote work", "limit":50}));
    let expected = all["results"].as_array().unwrap();
    assert_eq!(expected[0]["id"], "short");
    assert_eq!(expected.len(), 10);
    let long = expected.iter().find(|r| r["id"] == "long").unwrap();
    assert_eq!(long["match"]["turn"]["id"], "t1");
    let mut page = json!({"topic":"remote work","limit":1,"excerpt_chars":2});
    let mut seen = 0;
    loop {
        let response = search(&mut index, page.clone());
        assert_eq!(response["coverage"], all["coverage"]);
        for row in response["results"].as_array().unwrap() {
            let target = &expected[seen];
            for key in ["id", "revision", "words"] {
                assert_eq!(row[key], target[key]);
            }
            assert_eq!(row["match"]["reason"], target["match"]["reason"]);
            seen += 1;
        }
        if response["next_cursor"].is_null() {
            break;
        }
        page["cursor"] = response["next_cursor"].clone();
        page["limit"] = json!(4);
        page["excerpt_chars"] = json!(4000);
    }
    assert_eq!(seen, expected.len());
    index.docs.get_mut("short").unwrap().revision += 1;
    assert!(query::run(&mut index, "search_history", &page).is_err());
}

#[test]
fn keyword_topic_paging() {
    check_topic_paging(None);
}

#[test]
#[ignore = "requires verified local model"]
fn semantic_topic_paging() {
    check_topic_paging(Some(
        model::Model::load(Path::new(
            &std::env::var_os("XTALK_TEST_MODEL_DIR").unwrap(),
        ))
        .unwrap(),
    ));
}

#[test]
fn coverage_reconciles_and_respects_dates_and_speakers() {
    let mut one = meeting(
        "One",
        Some("2026-06-01"),
        &[("A", "sunny garden"), ("B", "sunny")],
    );
    let mut two = meeting("Two", None, &[("A", "rain")]);
    one.mark_me(Some("A".into())).unwrap();
    two.mark_me(Some("A".into())).unwrap();
    let mut idx = index_of(vec![
        one,
        two,
        meeting("Other", None, &[("A", "sunny")]),
        meeting("Empty", None, &[]),
    ]);
    let args = json!({"filter":{"me":true},"phrase":"sunny"});
    let stats = query::run(&mut idx, "history_stats", &args).unwrap();
    assert_eq!(stats["total"]["words"], 3);
    assert_eq!(stats["total"]["occurrences"], 1);
    assert_eq!(stats["coverage"]["eligible_records"], 2);
    assert_eq!(stats["coverage"]["matching_records"], 1);
    assert_eq!(stats["coverage"]["excluded"]["missing_text"], 1);
    assert_eq!(stats["coverage"]["excluded"]["missing_personal_label"], 1);
    assert_eq!(stats["missing_field_or_speaker"], 2);
    assert_eq!(search(&mut idx, args)["matches"], 1);
    let zero = search(&mut idx, json!({"filter":{"me":true},"phrase":"frost"}));
    assert_eq!(zero["coverage"]["eligible_records"], 2);
    assert_eq!(zero["coverage"]["matching_records"], 0);
    let none = search(
        &mut idx,
        json!({"filter":{"speaker":"absent"},"phrase":"sunny"}),
    );
    assert_eq!(none["coverage"]["eligible_records"], 0);
    assert_eq!(none["coverage"]["excluded"]["no_matching_speaker_text"], 3);
    let browse = search(&mut idx, json!({}));
    assert_eq!(
        browse["coverage"]["fields"],
        json!(["transcript", "transformed"])
    );
    let hits = search(&mut idx, json!({"filter":{"from":TIME}}));
    assert_eq!(hits["coverage"]["excluded"]["unknown_date"], 3);
    assert_eq!(
        hits["coverage"]["excluded"]["insufficient_date_precision"],
        1
    );
    let added = search(
        &mut idx,
        json!({"filter":{"from":"1900-01-01","added":true}}),
    );
    assert_eq!(added["matches"], 3);
    assert_eq!(added["coverage"]["date_basis"], "added");
    for f in [
        json!({"from":TIME,"until":TIME}),
        json!({"from":"2027-01-01","until":"2026-01-01"}),
        json!({"from":TIME,"until":"2026-05-29"}),
        json!({"min_seconds":4,"max_seconds":2}),
        json!({"min_words":10,"max_words":8}),
    ] {
        assert!(query::run(
            &mut idx,
            "history_stats",
            &json!({"filter":f,"phrase":"garden"})
        )
        .is_err())
    }
    let mut idx = history::Index::default();
    dict(
        &mut idx,
        "a",
        "microphone",
        "2026-11-01T01:30:00-04:00",
        "garden",
    );
    dict(
        &mut idx,
        "b",
        "microphone",
        "2026-11-01T01:30:00-05:00",
        "garden",
    );
    let fall = search(
        &mut idx,
        json!({"filter":{"from":"2026-11-01T01:30:00-04:00","until":"2026-11-01T01:30:00-05:00"}}),
    );
    assert_eq!(fall["matches"], 1);
    assert_eq!(fall["results"][0]["id"], "a");
    assert_eq!(
        search(
            &mut idx,
            json!({"filter":{"from":"2026-10-29","until":"2026-11-01T01:30:00-05:00"}})
        )["matches"],
        1
    );
}

#[test]
fn context_keeps_only_eligible_neighbours() {
    let mut idx = index_of(vec![meeting(
        "No meetings",
        Some("2026-06-01"),
        &[("A", "secret")],
    )]);
    for (id, time) in [
        ("a", "2026-06-01T09:59:00Z"),
        ("b", TIME),
        ("c", TIME),
        ("d", "2026-06-01T10:31:00Z"),
    ] {
        dict(
            &mut idx,
            id,
            "microphone",
            time,
            if id == "b" {
                "anchor"
            } else {
                "unrelated text"
            },
        );
    }
    dict(&mut idx, "ab", "import", "2026-06-01T09:59:30Z", "import");
    let leading = format!("{}word", ".".repeat(360));
    dict(&mut idx, "c", "microphone", TIME, &leading);
    let mut context = |args: Value| query::run(&mut idx, "history_context", &args);
    let r = context(json!({"id":"b","revision":1})).unwrap();
    let records = r["records"].as_array().unwrap();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0]["distance_seconds"], -60.);
    assert_eq!(records[0]["excerpt"]["text"], "unrelated text");
    assert_eq!(records[1]["anchor"], true);
    assert_eq!(records[2]["id"], "c");
    assert_eq!(records[2]["excerpt"]["text"], ".".repeat(350));
    assert_eq!(records[2]["excerpt"]["truncated_after"], true);
    assert_eq!(records[2]["distance_seconds"], 0.);
    let first = context(json!({"id":"a","revision":1,"same_source":false,"until":TIME})).unwrap();
    assert_eq!(first["records"][1]["id"], "ab");
    let last = context(json!({"id":"d","revision":1,"max_minutes":60,"before":1})).unwrap();
    assert_eq!(last["records"][0]["id"], "c");
    assert_eq!(last["records"].as_array().unwrap().len(), 2);
    assert!(context(json!({"id":"b","revision":2})).is_err());
    assert!(context(json!({"id":"b","revision":1,"until":TIME})).is_err());
}

#[test]
fn all_scopes_overview_and_revocation() {
    let (dir, db) = history(&[]);
    let root = dir.path();
    let host = access::Host::new(root);
    let grants = host.db().unwrap();
    grants
        .execute_batch("INSERT INTO grants VALUES('test','test','test',1,0)")
        .unwrap();
    let mut index = history::Index::default();
    let mut run = |name: &str, args: Value| {
        call(
            &mut index,
            root,
            "test",
            &json!({"name":name,"arguments":args}),
        )
    };
    let empty = run("history_overview", json!({})).unwrap();
    assert_eq!(empty["libraries"]["dictation"]["readable_records"], 0);
    assert_eq!(empty["libraries"].as_object().unwrap().len(), 1);
    let mut entry = Entry::new(
        "secret-id".into(),
        "import",
        "secret title".into(),
        None,
        0.,
        0,
    );
    entry.transcript = Some("secret words".into());
    entry.original_transcript = entry.transcript.clone();
    entry.transformed = Some("secret transformation".into());
    entry.transformed_revision = Some(entry.transcript_revision + 1);
    db.execute(
        "INSERT INTO entries(id,document) VALUES('secret-id',?1)",
        [serde_json::to_string(&entry).unwrap()],
    )
    .unwrap();
    std::fs::create_dir(root.join("meetings")).unwrap();
    let meetings = Connection::open(root.join("meetings/meetings.sqlite3")).unwrap();
    meetings
        .execute_batch(include_str!("../../migrations/meetings/001.sql"))
        .unwrap();
    let mut m = meeting("secret title", None, &[("A", "secret text here")]);
    m.mark_me(Some("A".into())).unwrap();
    m.duration = None;
    meetings
        .execute(
            "INSERT INTO meetings VALUES(?1,'',?2,?3)",
            rusqlite::params![m.id, m.revision as i64, serde_json::to_string(&m).unwrap()],
        )
        .unwrap();
    let batch = json!({"items":[{"id":"secret-id","revision":1},{"id":m.id,"revision":m.revision},{"id":"absent","revision":1}]});
    let anchor = json!({"id":"secret-id","revision":1});
    for (dict, meet) in [(true, false), (false, true), (true, true)] {
        grants
            .execute("UPDATE grants SET dictation=?1,meeting=?2", [dict, meet])
            .unwrap();
        let report = run("history_overview", json!({})).unwrap();
        assert!(!report.to_string().contains("secret"));
        assert!(!report.to_string().contains(&m.id));
        assert_eq!(report["libraries"].get("dictation").is_some(), dict);
        assert_eq!(report["libraries"].get("meeting").is_some(), meet);
        if dict {
            let a = &report["libraries"]["dictation"];
            assert_eq!(a["transcript_words"], 2);
            assert_eq!(a["missing_duration_records"], 0);
            assert_eq!(a["field_records"]["transformed"], 0);
            assert_eq!(a["sources"]["import"], 1);
        }
        if meet {
            let a = &report["libraries"]["meeting"];
            assert_eq!(a["with_personal_text"], 1);
            assert_eq!(a["unknown_dates"], 1);
            assert_eq!(a["missing_duration_records"], 1);
            assert_eq!(a["transcript_words"], 3);
        }
        let r = run("read_history_batch", batch.clone()).unwrap();
        for (i, granted) in [dict, meet].into_iter().enumerate() {
            if granted {
                assert_eq!(r["items"][i]["status"], "complete")
            } else {
                assert_eq!(r["items"][i], r["items"][2])
            }
        }
        assert_eq!(run("history_context", anchor.clone()).is_ok(), dict);
        let s = run(
            "search_history",
            json!({"phrase":"secret","filter":{"field":"transcript"}}),
        )
        .unwrap();
        let t = run("history_stats", json!({"phrase":"secret"})).unwrap();
        assert_eq!(
            s["coverage"]["accessible_records"],
            usize::from(dict) + usize::from(meet)
        );
        assert_eq!(s["matches"], t["total"]["records_with_hits"]);
    }
    DURING.set(Some(Box::new(move || {
        grants.execute_batch("DELETE FROM grants").unwrap();
    })));
    for (name, args) in [
        ("read_history_batch", batch),
        ("history_overview", json!({})),
        ("history_context", anchor),
    ] {
        assert_eq!(run(name, args), Err(access::DENIED.into()));
    }
}

#[test]
fn revocation_wins_over_refresh_failure_and_drops_cached_text() {
    let (dir, db) = history(&[("a", "Title", "unpublished draft")]);
    let host = access::Host::new(dir.path());
    let grants = host.db().unwrap();
    grants
        .execute_batch("INSERT INTO grants VALUES('test','test','test',1,0)")
        .unwrap();
    DURING.set(Some(Box::new(move || {
        grants.execute_batch("DELETE FROM grants").unwrap();
        db.execute_batch("ALTER TABLE entries RENAME TO offline_entries")
            .unwrap();
    })));
    let mut index = history::Index::default();
    let req = json!({"method":"tools/call","id":1,"params":{
        "name":"read_history_batch",
        "arguments":{"items":[{"id":"a","revision":1}]}
    }});
    let reply = dispatch(&req, &mut index, dir.path(), "test");
    assert_eq!(reply["result"]["isError"], true);
    assert!(!reply.to_string().contains("unpublished draft"));
    assert!(index.docs.is_empty());
    assert_eq!(reply["result"]["content"][0]["text"], access::DENIED);
}

#[test]
fn unavailable_library_clears_a_previously_populated_index() {
    let (dir, db) = history(&[("a", "Title", "garden")]);
    let host = access::Host::new(dir.path());
    host.db()
        .unwrap()
        .execute_batch("INSERT INTO grants VALUES('test','test','test',1,0)")
        .unwrap();
    let mut index = history::Index::default();
    let req = json!({"method":"tools/call","id":1,"params":{"name":"history_overview"}});
    let first = dispatch(&req, &mut index, dir.path(), "test");
    assert_eq!(
        first["result"]["structuredContent"]["libraries"]["dictation"]["readable_records"],
        1
    );
    assert_eq!(index.docs.len(), 1);
    db.execute_batch("ALTER TABLE entries RENAME TO offline_entries")
        .unwrap();
    let failed = dispatch(&req, &mut index, dir.path(), "test");
    assert_eq!(failed["result"]["isError"], true);
    assert!(index.docs.is_empty());
}

#[test]
fn invalid_dates_never_become_free_form_statistics_keys() {
    let mut index = history::Index::default();
    dict(&mut index, "a", "microphone", "invalid metadata", "garden");
    let stats = query::run(&mut index, "history_stats", &json!({"phrase":"garden"})).unwrap();
    assert_eq!(stats["months"]["unknown"]["records"], 1);
    assert!(!stats.to_string().contains("invalid"));
}

#[test]
fn concurrent_changes_are_rechecked_before_returning_results() {
    let (dir, db) = history(&[("a", "Title", "initial")]);
    let host = access::Host::new(dir.path());
    host.db()
        .unwrap()
        .execute_batch("INSERT INTO grants VALUES('test','test','test',1,0)")
        .unwrap();
    let mut index = history::Index::default();
    let mut run = |name: &str, args: Value| {
        call(
            &mut index,
            dir.path(),
            "test",
            &json!({"name":name,"arguments":args}),
        )
        .unwrap()
    };
    db.execute_batch(
        "UPDATE entries SET document=json_set(document,'$.original_transcript','old')",
    )
    .unwrap();
    let during = |sql: &'static str| {
        let db = Connection::open(dir.path().join("x-talk.sqlite3")).unwrap();
        DURING.set(Some(Box::new(move || db.execute_batch(sql).unwrap())));
    };
    during("UPDATE entries SET document=json_set(document,'$.transcript','edited','$.revision',2)");
    let r = run(
        "read_history_batch",
        json!({"items":[{"id":"a","revision":1}]}),
    );
    assert_eq!(r["items"][0]["status"], "stale");
    during("UPDATE entries SET document=json_set(document,'$.original_transcript',NULL,'$.revision',3)");
    let r = run(
        "search_history",
        json!({"filter":{"field":"original"},"phrase":"old"}),
    );
    assert_eq!(r["matches"], 0);
    during("UPDATE entries SET deleting=1");
    let r = run(
        "read_history_batch",
        json!({"items":[{"id":"a","revision":3}]}),
    );
    assert_eq!(r["items"][0]["status"], "unavailable");
    add(&db, "b", "Title", "more");
    during("DELETE FROM entries");
    assert_eq!(
        run("history_overview", json!({}))["libraries"]["dictation"]["readable_records"],
        0
    );
}

#[test]
#[ignore = "requires verified local model"]
fn semantic_evidence_and_fallback() {
    let mut index = history::Index {
        model: Some(
            model::Model::load(Path::new(
                &std::env::var_os("XTALK_TEST_MODEL_DIR").unwrap(),
            ))
            .unwrap(),
        ),
        ..Default::default()
    };
    dict(&mut index, "cat", "microphone", TIME, "adopting a kitten");
    let r = search(&mut index, json!({"topic":"cats pets"}));
    assert_eq!(r["results"][0]["match"]["reason"], "semantic");
    assert_eq!(r["results"][0]["match"]["semantic_window"]["start"], 0);
    assert_eq!(
        search(&mut index, json!({"topic":"kitten"}))["results"][0]["match"]["reason"],
        "hybrid"
    );
    let mut other = index_of(vec![meeting(
        "Shared",
        Some("2026-01-03"),
        &[
            ("A", "mandatory phrase"),
            ("B", "we adopted a kitten from the shelter"),
            ("A", &"hiking directions mountain ".repeat(150)),
        ],
    )]);
    index.docs.append(&mut other.docs);
    let r = search(
        &mut index,
        json!({"topic":"kitten","phrase":"mandatory phrase","filter":{"source":"recording"}}),
    );
    let m = &r["results"][0]["match"];
    assert_eq!(m["turn"]["id"], "t0");
    assert_eq!(m["keywords"][0]["turn"], "t1");
    assert_eq!(m["keywords"][0]["in_excerpt"], false);
    for filter in [
        json!({"speaker":"A"}),
        json!({"source":"microphone"}),
        json!({"from":"2026-02-01"}),
    ] {
        assert_eq!(
            search(
                &mut index,
                json!({"topic":"kitten","phrase":"mandatory phrase","filter":filter})
            )["matches"],
            0
        );
    }
    assert_eq!(
        search(&mut index, json!({"topic":"zyqvdgpxtr"}))["fallback_reason"],
        "no_known_terms"
    );
}
