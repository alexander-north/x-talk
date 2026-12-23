<script lang="ts">
  import { api } from '../ipc';
  import type { Entry } from '../types';
  import CopyButton from './CopyButton.svelte';

  let {
    entry = $bindable(),
    busy,
    run,
  }: {
    entry: Entry;
    busy: boolean;
    run: (work: () => Promise<unknown>, success?: string) => Promise<boolean>;
  } = $props();
  let confirming = $state(false);

  async function remove() {
    if (await run(() => api.deleteOriginal(entry), 'Original deleted')) {
      entry = { ...entry, original_transcript: null };
    }
    confirming = false;
  }
</script>

{#if entry.original_transcript && entry.original_transcript !== entry.transcript}
  <details class="original">
    <summary>Original transcription</summary>
    <p class="help">
      x-talk keeps the first transcription after edits and retries. MCP clients with access to
      dictations can read it.
    </p>
    <div class="output" role="textbox" aria-label="Original transcription" aria-readonly="true" aria-multiline="true" tabindex="0">{entry.original_transcript}</div>
    <div class="actions">
      <CopyButton
        available
        label="Copy original"
        copy={() => run(() => api.copy(entry.id, 'original'), 'Copied')}
      />
      {#if confirming}
        <span class="help">This cannot be undone.</span>
        <button disabled={busy} onclick={() => (confirming = false)}>Keep original</button>
        <button class="danger" disabled={busy} onclick={remove}>Delete permanently</button>
      {:else}
        <button class="danger" disabled={busy} onclick={() => (confirming = true)}>Delete original</button>
      {/if}
    </div>
  </details>
{/if}

<style>
  .original { margin-top: 18px; }
  summary { cursor: pointer; font-size: 12px; color: var(--muted); }
  .help { margin: 10px 0; }
  .output { max-height: 30vh; min-height: 0; }
  .actions { justify-content: flex-end; margin-top: 10px; }
</style>
