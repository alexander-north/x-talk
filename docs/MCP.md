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

Topic matches are suggestions. Use a phrase for required consecutive whole words. Search checks titles, current dictations and their current cleaned outputs together. Chinese, Japanese and Thai phrases match by character. Related topics need the optional English model. Read and statistics default to the transcript. Transcription services may omit filler words. Original dictations are available only when retained at transcription time.

## Troubleshooting

- **No connection** — Start x-talk, check the executable path, and verify both environment variables. Use a separate grant for each client.
- **No related results** — Literal search works immediately. In **Settings → General**, download the optional English model. Retry an interrupted download. The desktop prepares its index in memory and pauses background work during capture. Each MCP process builds its own index on demand, so the first topic search can take longer.
- **Record or earlier results changed** — Search again for a current revision, or restart pagination without a cursor. Unrelated new recordings do not interrupt paging.
- **Disconnected after an update** — The Windows installer closes every running copy of x-talk, including the ones your clients started. Restart the connection in the client. On a Mac, restart it to use the new version.
- **Unreadable records** — A result's `unreadable_records` above zero means those recordings are missing from the answer and its counts.
- **Missing meetings** — Check the grant, meeting dates, selected speaker and transcript availability. Search the brief explicitly for generated summaries.

The optional model is [Potion Base 8M by minishlab](https://huggingface.co/minishlab/potion-base-8M/tree/bf8b056651a2c21b8d2565580b8569da283cab23). The [pinned model card](https://huggingface.co/minishlab/potion-base-8M/blob/bf8b056651a2c21b8d2565580b8569da283cab23/README.md) specifies the MIT License. See [NOTICE](../NOTICE) for the terms. x-talk verifies the downloaded files before use. No model download is required to grant access.
