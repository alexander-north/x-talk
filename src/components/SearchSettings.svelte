<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../ipc';

  let installed = $state(false);
  let busy = $state(false);
  let error = $state('');

  async function load(download = false) {
    busy = true;
    error = '';
    try {
      installed = (await api.mcp(download ? 'download' : 'status')).installed;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
  onMount(() => { void load(); });
</script>

<h2>Semantic search</h2>
{#if installed}
  <p class="help">English search is installed. Transcripts and Meetings can find related ideas offline.</p>
{:else}
  <p class="help">Find related ideas in English even when you forget the exact words.
    One download from Hugging Face enables offline search in both libraries and MCP. Your history stays on this device during search.</p>
  <button disabled={busy} onclick={() => load(true)}>{busy ? 'Preparing search…' : 'Download search model · 31 MB'}</button>
  {#if error}<p role="alert" class="error-text">{error} Literal search still works.</p>{/if}
{/if}
