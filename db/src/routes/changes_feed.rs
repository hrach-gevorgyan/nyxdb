//! `GET`/`POST /{db}/_changes`: normal, longpoll and continuous feeds,
//! optionally filtered to a list of doc ids (`filter=_doc_ids`).

use super::*;
use std::collections::HashSet;

/// Ids a `filter=_doc_ids` feed is limited to; `None` means every doc.
pub(super) type DocFilter = Option<Arc<HashSet<String>>>;

fn passes(filter: &DocFilter, id: &str) -> bool {
    filter.as_ref().is_none_or(|ids| ids.contains(id))
}

#[derive(serde::Deserialize)]
pub(super) struct ChangesParams {
    since: Option<String>,
    style: Option<String>,
    feed: Option<String>,
    timeout: Option<u64>,
    /// Milliseconds, or `true` for `CouchDB`'s default of 60 s.
    heartbeat: Option<String>,
    /// At most this many rows; `last_seq` is then the last returned row's seq.
    limit: Option<usize>,
    /// Only `_doc_ids` is supported; any other filter is refused rather
    /// than ignored, since ignoring it would send every doc.
    filter: Option<String>,
    /// For `GET` with `filter=_doc_ids`: a JSON array of ids.
    doc_ids: Option<String>,
    /// `NyxDB`'s own: leaves out docs whose deletion is at or before this seq.
    /// For a client that was empty when the db was at that seq: it never had
    /// them, and on an old db they are most of the feed. Later deletions
    /// are always sent. `CouchDB` ignores the parameter.
    skip_deleted_to: Option<u64>,
}

/// What a feed's rows hold.
#[derive(Clone, Copy, Default)]
pub(super) struct Rows {
    /// `style=all_docs`: every leaf, not just the winner.
    all_leaves: bool,
    skip_deleted_to: u64,
}

fn bad_filter(reason: &'static str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "bad_request", reason)
}

/// The `filter=_doc_ids` list, from the POST body's `doc_ids` or the
/// `doc_ids` query parameter, as `CouchDB` takes it. Without `filter`,
/// `doc_ids` is ignored, also as in `CouchDB`.
pub(super) fn doc_filter(params: &ChangesParams, body: &[u8]) -> Result<DocFilter, ApiError> {
    const NOT_STRINGS: &str = "doc_ids must be a JSON array of strings";
    match params.filter.as_deref() {
        None | Some("") => return Ok(None),
        Some("_doc_ids") => {}
        Some(_) => return Err(bad_filter("only filter=_doc_ids is supported")),
    }
    let body: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        serde_json::from_slice(body).map_err(|_| bad_filter("invalid JSON body"))?
    };
    let ids = match (body.get("doc_ids"), params.doc_ids.as_deref()) {
        (Some(ids), _) => ids.clone(),
        (None, Some(query)) => serde_json::from_str(query).map_err(|_| bad_filter(NOT_STRINGS))?,
        (None, None) => return Err(bad_filter("filter=_doc_ids requires doc_ids")),
    };
    let ids = ids.as_array().ok_or_else(|| bad_filter(NOT_STRINGS))?;
    let ids = ids
        .iter()
        .map(|id| id.as_str().map(String::from))
        .collect::<Option<HashSet<_>>>()
        .ok_or_else(|| bad_filter(NOT_STRINGS))?;
    Ok(Some(Arc::new(ids)))
}

/// `heartbeat` as a duration: a number of ms, or `true` for 60 s (`CouchDB`'s
/// default). Anything else — absent, `false`, 0, garbage — means none.
pub(super) fn heartbeat_of(params: &ChangesParams) -> Option<Duration> {
    match params.heartbeat.as_deref()? {
        "true" => Some(Duration::from_secs(60)),
        ms => ms.parse::<u64>().ok().filter(|ms| *ms > 0).map(Duration::from_millis),
    }
}

/// `GET /{db}/_changes` — the core "what changed" feed, in all
/// three delivery modes `PouchDB`'s `live:true` sync relies on:
/// - normal: one JSON response with everything since `since`.
/// - `feed=longpoll`: holds the connection until something changes (or
///   `timeout` elapses), then responds exactly like normal mode.
/// - `feed=continuous`: streams newline-delimited JSON, catch-up rows
///   first, then live rows as writes happen.
pub(super) async fn changes(
    State(state): State<AppState>,
    Path(db_name): Path<String>,
    Query(params): Query<ChangesParams>,
) -> Result<Response, ApiError> {
    changes_with(state, db_name, params, &[]).await
}

/// `POST /{db}/_changes`: the same feed, with `{"doc_ids": [...]}` in the
/// body for `filter=_doc_ids` (what `PouchDB` sends for `doc_ids`).
pub(super) async fn changes_post(
    State(state): State<AppState>,
    Path(db_name): Path<String>,
    Query(params): Query<ChangesParams>,
    body: Bytes,
) -> Result<Response, ApiError> {
    changes_with(state, db_name, params, &body).await
}

async fn changes_with(state: AppState, db_name: String, params: ChangesParams, body: &[u8]) -> Result<Response, ApiError> {
    let filter = doc_filter(&params, body)?;
    let db = state.db(&db_name)?;
    let since: u64 = params.since.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0);
    let rows = Rows { all_leaves: params.style.as_deref() == Some("all_docs"), skip_deleted_to: params.skip_deleted_to.unwrap_or(0) };

    let heartbeat = heartbeat_of(&params);
    match params.feed.as_deref() {
        Some("continuous") => blocking(|| changes_continuous(&state, &db_name, db, since, rows, heartbeat, filter)),
        Some("longpoll") => {
            let feed = state.feeds.get_or_create(&db_name);
            changes_longpoll(feed, db, since, rows, params.limit, params.timeout, heartbeat, filter).await
        }
        _ => blocking(|| changes_normal(&db, since, rows, params.limit, &filter)),
    }
}

/// Of possibly-many `(seq, doc_id)` log entries for the same doc, keep
/// only the highest seq — matches real `CouchDB`'s `_changes`, which
/// reports one row per doc even if it changed multiple times in range.
pub(super) fn dedupe_latest(entries: Vec<(u64, String)>) -> Vec<(u64, String)> {
    let mut latest: HashMap<String, u64> = HashMap::new();
    for (seq, id) in entries {
        latest.entry(id).and_modify(|s| *s = (*s).max(seq)).or_insert(seq);
    }
    let mut result: Vec<(u64, String)> = latest.into_iter().map(|(id, seq)| (seq, id)).collect();
    result.sort_by_key(|(seq, _)| *seq);
    result
}

/// One `_changes` row for `doc_id`, or `None` if the doc is gone (its
/// database was deleted under the feed) or a deletion to leave out. A tree that can't be read is an
/// error, never a skipped row: skipping let the client's checkpoint pass a
/// change it never received.
pub(super) fn build_change_row(db: &Db, seq: u64, doc_id: &str, rows: Rows) -> Result<Option<Value>, ApiError> {
    let tree = db.get_tree(doc_id).map_err(|err| {
        tracing::error!("_changes: cannot read doc {doc_id:?}: {err}");
        internal_error()
    })?;
    let Some(tree) = tree else { return Ok(None) };
    let Some(winner) = tree.winner() else { return Ok(None) };
    let node = &tree.nodes[winner];
    if node.deleted && seq <= rows.skip_deleted_to {
        return Ok(None);
    }
    let changes: Vec<Value> = if rows.all_leaves {
        tree.leaves().into_iter().map(|rev| json!({"rev": rev})).collect()
    } else {
        vec![json!({"rev": winner})]
    };
    let mut row = json!({"seq": seq, "id": doc_id, "changes": changes});
    if node.deleted {
        row["deleted"] = json!(true);
    }
    Ok(Some(row))
}

pub(super) fn changes_normal(db: &Db, since: u64, rows: Rows, limit: Option<usize>, filter: &DocFilter) -> Result<Response, ApiError> {
    Ok(Json(changes_body(db, since, rows, limit, filter)?).into_response())
}

/// The normal-feed body. `last_seq` covers everything scanned, including
/// changes the filter left out, so a filtered client's checkpoint moves on.
pub(super) fn changes_body(db: &Db, since: u64, rows: Rows, limit: Option<usize>, filter: &DocFilter) -> Result<Value, ApiError> {
    let entries = db.changes_since(since).map_err(server_error)?;
    // `last_seq` is the highest seq this scan actually covered (or
    // `since` if it found nothing) — never the db's current seq read
    // afterwards. A write landing between the scan and that read would
    // otherwise sit below the client's new checkpoint without ever having
    // been returned, and be skipped forever (see doc/changelog.md, v0.1.7).
    let mut last_seq = entries.iter().map(|(seq, _)| *seq).max().unwrap_or(since);
    let results: Vec<Value> = dedupe_latest(entries)
        .iter()
        .filter(|(_, id)| passes(filter, id))
        .filter_map(|(seq, id)| build_change_row(db, *seq, id, rows).transpose())
        .take(limit.unwrap_or(usize::MAX))
        .collect::<Result<_, _>>()?;
    // With a `limit` that cut the feed short, the checkpoint must stop at
    // the last row actually returned so the next page resumes from there.
    if let Some(last) = results.last().filter(|_| limit.is_some_and(|n| n <= results.len())) {
        last_seq = last["seq"].as_u64().unwrap_or(last_seq);
    }
    Ok(json!({"results": results, "last_seq": last_seq}))
}

#[allow(clippy::too_many_arguments)] // the feed options, passed straight through
pub(super) async fn changes_longpoll(
    feed: ChangeFeed,
    db: Db,
    since: u64,
    rows: Rows,
    limit: Option<usize>,
    timeout_ms: Option<u64>,
    heartbeat: Option<Duration>,
    filter: DocFilter,
) -> Result<Response, ApiError> {
    // A filtered longpoll waits for a change it would report, as CouchDB
    // does: changes to other docs only move `since` along.
    let Some(heartbeat) = heartbeat else {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms.unwrap_or(60_000));
        let mut since = since;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let woke = wait_for_change(&db, &feed, since, left, || {}).await;
            let body = blocking(|| changes_body(&db, since, rows, limit, &filter))?;
            let empty = body["results"].as_array().is_some_and(Vec::is_empty);
            if !woke || !empty || filter.is_none() || left.is_zero() {
                return Ok(Json(body).into_response());
            }
            since = body["last_seq"].as_u64().unwrap_or(since);
        }
    };
    // With a heartbeat, CouchDB waits as long as it takes (the heartbeat
    // overrides `timeout`) and writes a newline every `heartbeat` so the
    // client (PouchDB aborts after heartbeat + 5 s of silence) and any
    // proxy keep the request open. The final body is ordinary JSON; JSON
    // parsers skip the leading newlines.
    let stream = futures::stream::unfold(Some((db, feed, since)), move |state| {
        let filter = filter.clone();
        async move {
            let (db, feed, since) = state?;
            let mut next = since;
            if wait_for_change(&db, &feed, since, heartbeat, || {}).await {
                match blocking(|| changes_body(&db, since, rows, limit, &filter)) {
                    Ok(body) if filter.is_none() || body["results"].as_array().is_some_and(|r| !r.is_empty()) => {
                        return Some((Ok::<_, std::io::Error>(Bytes::from(body.to_string())), None));
                    }
                    Ok(body) => next = body["last_seq"].as_u64().unwrap_or(since),
                    Err(_) => return None,
                }
            }
            Some((Ok(Bytes::from_static(b"\n")), Some((db, feed, next))))
        }
    });
    Response::builder()
        .header("Content-Type", "application/json")
        .body(Body::from_stream(stream))
        .map_err(server_error)
}

/// Waits until `db` has a change after `since`, or `wait` elapses.
///
/// Subscribes *before* checking storage: a write that lands after the
/// check is then still delivered to the subscription. The other way
/// round, a write between "check storage (nothing)" and "subscribe" was
/// missed, and the client sat out the whole timeout (60 s by default)
/// for a change that had already happened.
///
/// `between` runs right after the storage check — a no-op in
/// production; the test uses it to land a write in exactly that gap.
pub(super) async fn wait_for_change(db: &Db, feed: &ChangeFeed, since: u64, wait: Duration, between: impl FnOnce()) -> bool {
    let mut rx = feed.subscribe();
    if db.current_seq().map_or(true, |seq| seq > since) {
        return true;
    }
    between();
    tokio::time::timeout(wait, rx.recv()).await.is_ok()
}

/// Streaming state for `feed=continuous`. `queue` holds rows not yet
/// sent (catch-up rows initially, then re-catch-up rows after a lag
/// recovery); `last_seq` is the highest seq actually sent so far.
pub(super) struct ContinuousState {
    db: Db,
    rx: tokio::sync::broadcast::Receiver<ChangeEvent>,
    queue: std::collections::VecDeque<(u64, String)>,
    last_seq: u64,
    rows: Rows,
    /// Write a newline after this much silence, so the client and any
    /// proxy keep an idle feed open.
    heartbeat: Option<Duration>,
    filter: DocFilter,
}

pub(super) fn changes_continuous(
    state: &AppState,
    db_name: &str,
    db: Db,
    since: u64,
    rows: Rows,
    heartbeat: Option<Duration>,
    filter: DocFilter,
) -> Result<Response, ApiError> {
    let feed = state.feeds.get_or_create(db_name);
    let rx = feed.subscribe();

    let entries = db.changes_since(since).map_err(server_error)?;
    let last_seq = entries.iter().map(|(seq, _)| *seq).max().unwrap_or(since);
    let queue = dedupe_latest(entries).into_iter().filter(|(_, id)| passes(&filter, id)).collect();

    let initial = ContinuousState { db, rx, queue, last_seq, rows, heartbeat, filter };

    // A plain broadcast subscription silently drops messages once a slow
    // receiver falls behind the channel's fixed capacity (`RecvError::
    // Lagged`) — under load (many docs written faster than a subscriber
    // reads), that means permanently missing changes rather than an
    // occasional catch-up. Recovering by re-querying storage from
    // `last_seq` (instead of just resubscribing) is what makes this
    // correct rather than merely fast in the common case.
    let stream = futures::stream::unfold(initial, |mut st| async move {
        loop {
            if let Some((seq, id)) = st.queue.pop_front() {
                match blocking(|| build_change_row(&st.db, seq, &id, st.rows)) {
                    Ok(Some(row)) => {
                        st.last_seq = st.last_seq.max(seq);
                        return Some((Ok::<_, std::io::Error>(Bytes::from(format!("{row}\n"))), st));
                    }
                    Ok(None) => continue,
                    // End the feed before the unreadable row: the client
                    // reconnects from the last seq it actually got.
                    Err(_) => return None,
                }
            }

            let received = match st.heartbeat {
                Some(heartbeat) => match tokio::time::timeout(heartbeat, st.rx.recv()).await {
                    Ok(received) => received,
                    Err(_) => return Some((Ok(Bytes::from_static(b"\n")), st)),
                },
                None => st.rx.recv().await,
            };
            match received {
                Ok(event) => {
                    if event.seq <= st.last_seq {
                        continue;
                    }
                    if !passes(&st.filter, &event.doc_id) {
                        st.last_seq = event.seq;
                        continue;
                    }
                    match blocking(|| build_change_row(&st.db, event.seq, &event.doc_id, st.rows)) {
                        Ok(Some(row)) => {
                            st.last_seq = event.seq;
                            return Some((Ok(Bytes::from(format!("{row}\n"))), st));
                        }
                        Ok(None) => {}
                        Err(_) => return None,
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => match blocking(|| st.db.changes_since(st.last_seq)) {
                    Ok(missed) => {
                        let filter = &st.filter;
                        st.queue = dedupe_latest(missed).into_iter().filter(|(_, id)| passes(filter, id)).collect();
                    }
                    Err(_) => return None,
                },
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    Response::builder()
        .header("Content-Type", "application/json")
        .body(Body::from_stream(stream))
        .map_err(server_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::WriteLocks;

    /// A doc whose stored tree can't be read must fail `_changes`, not
    /// vanish from it: a silently dropped row lets the client's checkpoint
    /// move past a change it never got.
    #[test]
    fn changes_reports_an_unreadable_doc_instead_of_dropping_it() {
        let att = crate::storage::TestDir::new();
        let base = crate::kv::Store::temporary();
        let db = Db::open(&base, &att.0, "bad", &WriteLocks::default()).unwrap();
        let feed = ChangeFeed::default();
        for id in ["a", "b"] {
            db.update_tree(id, &feed, |tree| tree.insert_revision_chain(&["1-a".to_string()], false, json!({})))
                .unwrap();
        }
        db.docs.insert("a", &b"\xff\xff not a tree"[..]).unwrap();
        assert!(changes_body(&db, 0, Rows::default(), None, &None).is_err());
    }

    fn params(filter: Option<&str>, doc_ids: Option<&str>) -> ChangesParams {
        ChangesParams {
            since: None,
            style: None,
            feed: None,
            timeout: None,
            heartbeat: None,
            limit: None,
            filter: filter.map(String::from),
            doc_ids: doc_ids.map(String::from),
            skip_deleted_to: None,
        }
    }

    fn sorted(filter: DocFilter) -> Option<Vec<String>> {
        filter.map(|ids| {
            let mut ids: Vec<String> = ids.iter().cloned().collect();
            ids.sort();
            ids
        })
    }

    /// `filter=_doc_ids` takes ids from the body or the query; anything it
    /// can't honour is refused, never treated as "no filter".
    #[test]
    fn doc_filter_reads_body_or_query_and_refuses_what_it_cannot_honour() {
        let ab = Some(vec!["a".to_string(), "b".to_string()]);
        assert_eq!(sorted(doc_filter(&params(None, None), br#"{"doc_ids":["a"]}"#).unwrap()), None, "no filter: doc_ids ignored");
        assert_eq!(sorted(doc_filter(&params(Some("_doc_ids"), None), br#"{"doc_ids":["b","a"]}"#).unwrap()), ab);
        assert_eq!(sorted(doc_filter(&params(Some("_doc_ids"), Some(r#"["a","b"]"#)), b"").unwrap()), ab);
        assert_eq!(
            sorted(doc_filter(&params(Some("_doc_ids"), Some(r#"["q"]"#)), br#"{"doc_ids":["a","b"]}"#).unwrap()),
            ab,
            "the body wins over the query"
        );
        for (filter, query, body) in [
            ("app/by_type", None, &b"{}"[..]),
            ("_doc_ids", None, b"{}"),
            ("_doc_ids", None, br#"{"doc_ids":"a"}"#),
            ("_doc_ids", None, br#"{"doc_ids":[1]}"#),
            ("_doc_ids", None, b"{nope"),
            ("_doc_ids", Some("[a"), b""),
        ] {
            assert!(doc_filter(&params(Some(filter), query), body).is_err(), "{filter} {query:?} {body:?}");
        }
    }

    /// Filtered rows are left out, but `last_seq` still covers them.
    #[test]
    fn filtered_body_keeps_last_seq_moving() {
        let att = crate::storage::TestDir::new();
        let base = crate::kv::Store::temporary();
        let db = Db::open(&base, &att.0, "f", &WriteLocks::default()).unwrap();
        let feed = ChangeFeed::default();
        for id in ["a", "b", "c"] {
            db.update_tree(id, &feed, |tree| tree.insert_revision_chain(&["1-a".to_string()], false, json!({})))
                .unwrap();
        }
        let filter: DocFilter = Some(Arc::new(std::iter::once("b".to_string()).collect()));
        let body = changes_body(&db, 0, Rows::default(), None, &filter).unwrap();
        assert_eq!(body["results"].as_array().unwrap().len(), 1);
        assert_eq!(body["results"][0]["id"], "b");
        assert_eq!(body["last_seq"], db.current_seq().unwrap());
    }

    /// Old deletions are left out, later ones never, and a limit counts only
    /// the rows sent, so a short page still means the end.
    #[test]
    fn skip_deleted_to_leaves_out_only_deletions_up_to_that_seq() {
        let att = crate::storage::TestDir::new();
        let base = crate::kv::Store::temporary();
        let db = Db::open(&base, &att.0, "s", &WriteLocks::default()).unwrap();
        let feed = ChangeFeed::default();
        let write = |id: &str, revs: &[&str], deleted: bool| {
            let revs: Vec<String> = revs.iter().map(ToString::to_string).collect();
            db.update_tree(id, &feed, |tree| tree.insert_revision_chain(&revs, deleted, json!({}))).unwrap();
        };
        for id in ["old", "kept", "late"] {
            write(id, &["1-a"], false);
        }
        write("old", &["2-b", "1-a"], true);
        let empty_at = db.current_seq().unwrap();
        write("late", &["2-b", "1-a"], true);
        let ids = |rows: Rows, limit| {
            let body = changes_body(&db, 0, rows, limit, &None).unwrap();
            let ids: Vec<String> = body["results"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
            (ids, body["last_seq"].as_u64().unwrap())
        };
        let skip = Rows { all_leaves: true, skip_deleted_to: empty_at };
        let end = db.current_seq().unwrap();
        assert_eq!(ids(skip, None), (vec!["kept".to_string(), "late".into()], end));
        assert_eq!(ids(skip, Some(2)).0.len(), 2);
        assert_eq!(ids(Rows::default(), None).0.len(), 3);
    }

    /// A write that lands after longpoll has checked storage (found
    /// nothing) but before it starts listening must still wake it — it
    /// used to be missed, and the client sat out the full timeout (60 s by
    /// default) for a change that had already happened.
    #[tokio::test]
    async fn longpoll_sees_a_write_landing_right_after_its_storage_check() {
        let att = crate::storage::TestDir::new();
        let base = crate::kv::Store::temporary();
        let db = Db::open(&base, &att.0, "lp", &WriteLocks::default()).unwrap();
        let feed = ChangeFeed::default();
        let started = std::time::Instant::now();
        let woke = wait_for_change(&db, &feed, 0, Duration::from_secs(3), || {
            db.update_tree("doc", &feed, |tree| tree.insert_revision_chain(&["1-a".to_string()], false, json!({})))
                .unwrap();
        })
        .await;
        assert!(woke, "longpoll timed out instead of seeing the write");
        assert!(started.elapsed() < Duration::from_secs(1), "took {:?}", started.elapsed());
    }
}
