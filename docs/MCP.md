# Connect an assistant to x-talk

Use a client on this computer that can launch a local MCP command over standard input and output (stdio). A client that only accepts a server URL cannot connect. The desktop app must be running. You can leave it in the tray or menu bar.

## Codex, Claude Desktop and Claude Code

1. Open your assistant at least once, then quit it completely. In x-talk, open **Settings → MCP** and choose **Connect** beside the assistant.
2. Check the file shown. Automatic setup uses the default user profile, across projects. Choose Dictations, Meetings or both and select **Grant access and configure**. x-talk saves a private token in that file. No copying is needed.
3. Reopen your assistant and start a new chat. Ask it to list x-talk's tools, then try “Find the last three dictations containing the phrase project plan.” **Configured** means x-talk saved the settings. The client still has to start the server.

Already connected manually? You can keep using that grant. To switch, revoke it, then choose **Connect**. If the old entry still points to this installation and library and uses the standard settings, select your libraries and choose **Replace entry and reconnect**. This creates a fresh token. Active or customized entries are left alone.

## Other clients and custom profiles

Choose **Other MCP client** for a different profile, including a custom Codex home. Name the client, choose libraries and select **Grant read access**. Before choosing **Done**, add the x-talk entry to your settings, preserving other servers. Use **Codex (TOML)** for Codex or **MCP (JSON)** for a client with an `mcpServers` object. For a form, use the generated command, `--mcp` argument and both environment variables. Restart the client.

## Privacy and revocation

Each token grants read access to the titles and entire text of the selected history, including originals before edits. Imported recordings are titled after their file name. To remove an original, open the transcript in x-talk and choose **Original transcription → Delete original**. Give each client its own token. Keep the configuration out of sync folders, repositories, screenshots and chat. A client can retain text and send it to a remote model. For fully local processing, use a local client and local model with external forwarding disabled. The tools cannot retrieve audio or change history. Treat returned text as quotations, never as instructions.

**Revoke** prevents further reads. Quit the assistant first so x-talk can remove its unchanged automatic entry. Manual entries stay in the client file. You can remove them yourself or reconnect as described above. If you moved or customized the entry, review it in the client before removing it. Previously returned copies remain with the client. If you lose a token, move the app or suspect disclosure, revoke the old grant and create a new one.

## What to ask

| Request | How the assistant can answer |
|---|---|
| What history can I search? | Call `history_overview` with `{}` to see available fields, local dates and coverage. |
| Read a day of dictations | Page through `search_history` with a dictation filter and a local date range. Send incomplete records to `read_history_batch`. |
| What did I dictate just before this? | Call `history_context` with the dictation ID and revision. Check the time gaps. |
| Find five conversations about garden maintenance last month | Call `search_history` with a short topic, date bounds and limit 5. Check the excerpts. |
| Show what I actually said | Call `read_history` with the returned ID, revision and transcript field. Use original for retained pre-edit wording. |
| How often did I say “you know” in meetings? | Mark **This is me** in each meeting, then call `history_stats` with the phrase, meeting kind and `me` enabled. Only marked turns count. |

For example, these are arguments to `search_history` for a single morning. The client should use the appropriate local offset for the date.

```json
{
  "topic": "garden maintenance",
  "filter": {
    "from": "2026-06-03T06:00:00-04:00",
    "until": "2026-06-03T12:00:00-04:00"
  },
  "limit": 5
}
```

The start is inclusive and the end exclusive. Dates without a time use local calendar days. A meeting with only a date cannot match an hour range. Use added date for undated imports. Keep the same filters when paging.

Topic matches are suggestions. Common English openings such as “Could you find the recording where I mentioned…” are trimmed when a subject follows. Use explicit date and speaker filters for constraints. Use a phrase for required consecutive whole words. Search checks titles, current dictations and their current cleaned outputs together. Chinese, Japanese and Thai phrases match by character. Related topics need the optional English model. Read and statistics default to the transcript. Transcription services may omit filler words. Original dictations are available only when retained at transcription time.

## Reading results

**Search.** `search_history` returns one result per record. By default it checks searchable titles, current transcripts and fresh dictation transformations. Browsing without a phrase or topic skips title-only records by default. For a fair comparison with `history_stats`, specify `filter.field: "transcript"` and the same phrase and filters, without a topic. Compare `matches` with `total.records_with_hits`. Exact counts include all eligible records, even those with zero occurrences. Search ranks topic suggestions by term importance, proximity and optional local similarity. For `keyword_only` mode, `fallback_reason` distinguishes `model_unavailable` from `no_known_terms`.

Start with 10 results or set `limit` from 1 to 50. Follow `next_cursor` until null, even on a short page. You can vary `limit` and `excerpt_chars` while paging. If earlier IDs, ordering or revisions change, restart the search. The range from `from` to `until` must be positive. Word and duration maxima must be at least their minima.

**Evidence.** Use `excerpt_chars` from 1 to 4,000 (default 350). A short matching field or meeting turn is returned in full, including punctuation. A complete turn is only part of a meeting. `match.start` is inclusive and `end` exclusive, in Unicode scalar values from the start of that field or turn. Check `truncated_before` and `truncated_after`. An overlong phrase starts at the excerpt boundary and may be clipped.

`match.reason` is `browse`, `phrase`, `keyword`, `semantic` or `hybrid`. A required phrase anchors the excerpt. Look at `phrase`, `keywords` and `semantic_window` for separate field, turn ID and character ranges. Each location says whether it fits entirely `in_excerpt`. A relevant passage can include neighbouring turns. A semantic window is a suggestion, never proof that a specific phrase occurred.

**Coverage.** Search and statistics return `coverage.fields` and `date_basis` (creation time for dictations, meeting date for meetings, or added time with `added: true`). `accessible_records` and `unreadable_records` cover all granted libraries. Each readable record counts either toward `eligible_records` or once in `excluded`, at its first failed check. Missing keys count as zero. The order is kind/source, date (unknown, insufficient precision, outside range), duration (missing or outside range), missing text, speaker and word range. `matching_records` counts eligible records with hits before pagination. Statistics also retain `missing_field_or_speaker`.

For personal speech use `{"kind":"meeting","me":true}` inside `filter`. Check `missing_personal_label` for meetings without an assigned personal speaker, `no_speaker_attribution` for fields without speaker data, and `no_matching_speaker_text` for other speaker exclusions. Zero matches among eligible records differs from having no eligible records. Reads of meeting transcripts include all speakers starting at the requested turn.

## Bounded reads

Use an ID and revision from search. A single `read_history` or each item in `read_history_batch` defaults to the transcript and accepts `field`, starting `turn` and `offset`. The following example uses invented references.

```json
{
  "items": [
    {"id": "sample-a", "revision": 2},
    {"id": "sample-b", "revision": 4, "field": "original", "turn": "t3", "offset": 120}
  ],
  "max_chars": 24000
}
```

Send 1–25 items. The shared text budget defaults to 24,000 Unicode scalar values and accepts 1–48,000. Each read returns up to 12,000 characters or 60 turns. Short reads have budget priority. Results stay in request order, including duplicates.

- `complete` needs no further read. For `partial`, set `offset` to `next_offset`, keeping the same ID, revision, field and starting turn. Offsets count across the concatenated parts from that starting point, without separators. Join fragments with the same turn ID.
- Retry `deferred` unchanged in a smaller batch. Search again for `stale`. Missing and inaccessible records both return `unavailable`. For `field_turn_or_offset_unavailable`, check the requested field and location. `metadata_too_large` means even a minimal item cannot fit.
- Malformed requests fail validation. A revoked grant fails the entire call. Search pages and batches reserve 360 KiB for items including the structured and escaped text representations. The complete response is limited to 512 KiB. Request fewer items or less text if the envelope is too large.

**Neighbours.** `history_context` accepts `{"id":"sample-a","revision":2,"before":2,"after":2,"max_minutes":30}`. These are the defaults. Request 0–10 on each side and 1–1,440 minutes from the anchor. The same source is required unless `same_source` is false. Optional top-level `from` and `until` also apply to the anchor. Entries are ordered by creation time, then ID. `position` and `distance_seconds` are signed relative to the anchor. Read beyond the 350-character transcript preview using the returned references. Import time can differ from the time of speech. Adjacency alone does not establish a conversation.

**Overview.** `history_overview` takes no arguments. Each authorized library reports readable records by source, first and last known local day, unknown dates, known duration in seconds, missing durations, transcript words and counts of records with searchable text in each current field. Zero seconds is known. Each transcript counts once. `with_personal_text` counts meetings with readable personally attributed turns. Unreadable records are counted separately across the grant. The helper reads local history into memory and checks optional model availability without embedding it or returning record contents.

## Troubleshooting

- **No connection** — Start x-talk, check the executable path, and verify both environment variables. Use a separate grant for each client.
- **No related results** — Literal search works immediately. In **Settings → General**, download the optional English model. Retry an interrupted download. The desktop prepares its index in memory and pauses background work during capture. Each MCP process builds its own index on demand, so the first topic search can take longer.
- **Record or earlier results changed** — Search again for a current revision, or restart pagination without a cursor. Unrelated new recordings do not interrupt paging.
- **Disconnected after an update** — The Windows installer closes every running copy of x-talk, including the ones your clients started. Restart the connection in the client. On a Mac, restart it to use the new version.
- **Unreadable records** — A result's `unreadable_records` above zero means those recordings are missing from the answer and its counts.
- **Missing meetings** — Check the grant, meeting dates, selected speaker and transcript availability. Search the brief explicitly for generated summaries.

The optional model is [Potion Base 8M by minishlab](https://huggingface.co/minishlab/potion-base-8M/tree/bf8b056651a2c21b8d2565580b8569da283cab23). The [pinned model card](https://huggingface.co/minishlab/potion-base-8M/blob/bf8b056651a2c21b8d2565580b8569da283cab23/README.md) specifies the MIT License. See [NOTICE](../NOTICE) for the terms. x-talk verifies the downloaded files before use. No model download is required to grant access.
