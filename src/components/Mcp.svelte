<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type McpStatus } from '../ipc';

  let status = $state<McpStatus>();
  let name = $state('');
  let dictation = $state(false);
  let meeting = $state(false);
  let busy = $state('');
  let error = $state('');

  async function run(action: string, value = '') {
    busy = action;
    error = '';
    try {
      status = await api.mcp(action, value, dictation, meeting);
      if (action === 'create') {
        name = '';
        dictation = meeting = false;
      }
    } catch (e) {
      error = String(e);
    } finally {
      busy = '';
    }
  }
  onMount(() => { void run('status'); });
</script>

<h3>Local assistant access</h3>
<p class="help">Allow a trusted MCP client on this computer to read text while x-talk is running.
  Anyone with its token can read the entire selected history: titles, text and original
  transcriptions from before edits. Open a transcript to view or delete its original.
  A client may send results to a cloud model. Audio stays private.</p>
{#if error}<p role="alert" class="error-text">{error}</p>{/if}
{#if status}
  {#each status.clients as client}
    <div class="grant">
      <div><strong>{client.name}</strong>
        <p class="help">{[client.dictation && 'Dictations', client.meeting && 'Meetings'].filter(Boolean).join(' · ')}</p>
      </div>
      <button disabled={!!busy} onclick={() => run('revoke', client.id)}>Revoke</button>
    </div>
  {:else}
    <p class="help">No clients have access.</p>
  {/each}
  {#if status.config}
    <p>Save this private configuration in your MCP client. The token is shown only once.</p>
    <textarea aria-label="Private MCP configuration" readonly rows="10" value={JSON.stringify(status.config, null, 2)} onclick={(e) => e.currentTarget.select()}></textarea>
    <button onclick={() => { if (status) status.config = null; }}>Done</button>
  {:else}
    <label>Client name<input maxlength="80" bind:value={name} placeholder="My local assistant" /></label>
    <div class="choices">
      <label class="check"><input type="checkbox" bind:checked={dictation} /> Dictations</label>
      <label class="check"><input type="checkbox" bind:checked={meeting} /> Meetings</label>
    </div>
    <button class="primary" disabled={!!busy || !name.trim() || !(dictation || meeting)} onclick={() => run('create', name)}>Grant read access</button>
    {#if !status.installed}<p class="help">To find related ideas offline, download the search model in General.</p>{/if}
  {/if}
{/if}

<style>
  .grant, .choices, .choices label { display: flex; align-items: center; gap: 12px; }
  .grant { justify-content: space-between; overflow-wrap: anywhere; }
  .choices { flex-wrap: wrap; }
  textarea { width: 100%; font-family: monospace; }
</style>
