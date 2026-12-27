<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type McpStatus } from '../ipc';

  const assistants = ['Codex', 'Claude Desktop', 'Claude Code'];
  const manual = 'Other MCP client';
  let status = $state<McpStatus>();
  let selected = $state('');
  let name = $state('');
  let dictation = $state(false);
  let meeting = $state(false);
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');
  let useToml = $state(false);
  let output = $state<HTMLTextAreaElement>();

  function reset() {
    selected = name = error = notice = '';
    dictation = meeting = useToml = false;
    if (status) status.config = status.toml = status.preview = null;
  }

  function choose(client: string) {
    reset();
    selected = client;
    if (client !== manual) void run('preview', client);
  }

  async function run(action: string, value = '') {
    busy = true;
    error = notice = '';
    try {
      const result = await api.mcp(action, value, dictation, meeting, status?.preview?.binding);
      reset();
      status = result;
      if (action === 'preview') selected = value;
      if (action === 'connect') notice = value + ' configured. Reopen ' + value + ' and ask for your latest recording in a new chat.';
      if (action === 'revoke') notice = result.warning || 'Access revoked.';
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function copy() {
    if (!output) return;
    try {
      await navigator.clipboard.writeText(output.value);
      notice = 'Copied. Keep this token private.';
    } catch {
      output.select();
      notice = 'Use your keyboard to copy the selected text.';
    }
  }
  onMount(() => { void run('status'); });
</script>

<h3>Local assistant access</h3>
<p class="help">Trusted assistants can read your selected history while x-talk is running.
  This includes titles, text and saved originals before edits. Audio stays private.
  Assistants may send results to a cloud model.</p>
{#if error}<p role="alert" class="error-text">{error}</p>{/if}
{#if notice}<p role="status">{notice}</p>{/if}
{#if status}
  <div class="credential-list">
    {#if status.config}
      <section class="credential-row">
        <label>Configuration format
          <select bind:value={useToml}>
            <option value={false}>MCP (JSON)</option>
            <option value={true}>Codex (TOML)</option>
          </select>
        </label>
        <p class="help">Add the x-talk entry to your client settings. Preserve existing servers.
          This private token is shown only once.</p>
        <textarea bind:this={output} aria-label="Private MCP configuration" readonly rows="8"
          value={useToml ? status.toml : JSON.stringify(status.config, null, 2)}
          onclick={(e) => e.currentTarget.select()}></textarea>
        <div class="actions">
          <button onclick={copy}>Copy configuration</button>
          <button class="primary" onclick={reset}>Done</button>
        </div>
      </section>
    {:else if selected}
      <section class="credential-row">
        <strong>{selected === manual ? 'Manual setup' : 'Connect ' + selected}</strong>
        {#if selected === manual}
          <label>Client name<input maxlength="80" bind:value={name} placeholder="My local assistant" /></label>
        {:else if status.preview}
          <p class="help">Quit {selected} first. x-talk will save a server entry and private token in this file.</p>
          <code>{status.preview.path}</code>
          {#if status.preview.replace}
            <p>The existing x-talk entry has an inactive token. Reconnecting will replace that entry and grant access to the libraries you select below.</p>
          {/if}
        {/if}
        {#if selected === manual || status.preview}
          <p>Choose which libraries anyone with the token can read, including future recordings.</p>
          <div class="choices">
            <label class="check"><input type="checkbox" bind:checked={dictation} /> Dictations</label>
            <label class="check"><input type="checkbox" bind:checked={meeting} /> Meetings</label>
          </div>
        {/if}
        <div class="actions">
          {#if selected === manual}
            <button class="primary" disabled={busy || !name.trim() || !(dictation || meeting)} onclick={() => run('create', name)}>Grant read access</button>
          {:else}
            {#if status.preview}
              <button class="primary" disabled={busy || !(dictation || meeting)} onclick={() => run('connect', selected)}>{status.preview.replace ? 'Replace entry and reconnect' : 'Grant access and configure'}</button>
            {/if}
            <button disabled={busy} onclick={() => choose(manual)}>Set up manually</button>
          {/if}
          <button disabled={busy} onclick={reset}>Cancel</button>
        </div>
      </section>
    {:else}
      {#each status.clients as client}
        <section class="credential-row credential-summary">
          <div><h3>{client.name}</h3>
            <span class="credential-status"><span class="status-dot configured"></span>
              {[client.managed ? 'Configured' : 'Manual', client.dictation && 'Dictations', client.meeting && 'Meetings'].filter(Boolean).join(' · ')}
            </span>
          </div>
          <button class="subtle-button danger" disabled={busy} onclick={() => run('revoke', client.id)}>Revoke</button>
        </section>
      {/each}
      {#each assistants as client}
        {#if !status.clients.some(c => c.name === client)}
          <section class="credential-row credential-summary">
            <strong>{client}</strong>
            <button aria-label={'Connect ' + client} disabled={busy} onclick={() => choose(client)}>Connect</button>
          </section>
        {/if}
      {/each}
      <button class="other" disabled={busy} onclick={() => choose(manual)}>{manual}</button>
      {#if !status.installed}<p class="help">To find related ideas offline, download the search model in General.</p>{/if}
    {/if}
  </div>
{/if}

<style>
  .credential-row { overflow-wrap: anywhere; }
  .choices, .choices label { display: flex; align-items: center; gap: 12px; }
  .choices, .actions { flex-wrap: wrap; margin-top: 14px; }
  .other { align-self: flex-start; }
  code { user-select: text; font-size: 12px; }
  textarea { width: 100%; font-family: monospace; }
</style>
