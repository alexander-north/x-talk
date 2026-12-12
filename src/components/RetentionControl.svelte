<script lang="ts">
  import { untrack } from 'svelte';
  import { api, message, type RetentionPreview } from '../ipc';
  import { notify } from '../notifications';
  let {
    meetings = false,
    value,
    saved,
  }: { meetings?: boolean; value: number | null; saved: (limit: number | null) => Promise<void> } = $props();
  let unlimited = $state(untrack(() => value === null));
  let limit = $state<number | undefined>(untrack(() => value ?? (meetings ? 50 : 100)));
  let count = $derived(unlimited ? null : limit);
  let preview = $state<RetentionPreview | null>(null);
  let busy = $state(false);
  let error = $state('');
  let dialog = $state<HTMLDialogElement>();
  $effect(() => {
    if (preview && dialog && !dialog.open) dialog.showModal();
  });
  function reset() {
    unlimited = value === null;
    limit = value ?? (meetings ? 50 : 100);
    error = '';
    preview = null;
  }
  async function submit(confirmation: string | null) {
    if (busy || count === undefined) return;
    const requested = count;
    busy = true;
    error = '';
    try {
      const result = await api.retention(meetings, requested, confirmation);
      if (!confirmation) {
        preview = result;
        return;
      }
      preview = null;
      await saved(requested);
      notify('Audio retention saved');
    } catch (e) {
      preview = null;
      error = message(e);
    } finally {
      busy = false;
    }
  }
</script>

<h2>Audio retention</h2>
<form
  onsubmit={(e) => {
    e.preventDefault();
    void submit(null);
  }}
>
  <label class="check"
    ><input type="checkbox" disabled={busy} bind:checked={unlimited} />Keep all {meetings
      ? 'meeting'
      : 'original'} audio</label
  >
  {#if !unlimited}
    <label
      >Keep audio for the latest N {meetings ? 'meetings' : 'entries'}
      <input
        aria-label={meetings ? 'Meeting audio retention' : 'Dictation audio retention'}
        type="number"
        disabled={busy}
        min="1"
        max="100000"
        step="1"
        required
        bind:value={limit}
      />
    </label>
  {/if}
  <p class="help">Saved text and imported source files stay intact. Review changes before applying them.</p>
  {#if error}<p class="error-text" role="alert">{error}</p>{/if}
  {#if count !== value}
    <div class="actions">
      <button type="button" disabled={busy} onclick={reset}>Cancel</button>
      <button class="primary" disabled={busy}>Preview retention</button>
    </div>
  {/if}
</form>
{#if preview}
  <dialog
    class="modal"
    bind:this={dialog}
    aria-labelledby="retention-title"
    oncancel={(e) => {
      if (busy) e.preventDefault();
      else reset();
    }}
  >
    <h2 id="retention-title">Change {meetings ? 'meeting' : 'dictation'} audio retention?</h2>
    <p>
      {count === null
        ? 'Keep all audio.'
        : 'Keep audio for the latest ' + count + ' ' + (meetings ? 'meetings' : 'entries') + '.'}
    </p>
    <p>
      {#if preview.files}This permanently removes {preview.files} saved audio {preview.files === 1
          ? 'file'
          : 'files'} from {preview.recordings}
        {preview.recordings === 1 ? 'recording' : 'recordings'}.{:else}No audio files will be removed now.{/if}
      {#if preview.protected}
        Protected recordings outside the limit · {preview.protected}. Cleanup applies when protection ends.{/if}
    </p>
    <p>Text and imported source files stay intact. The limit also applies to future recordings.</p>
    <div class="actions dialog-actions">
      <button disabled={busy} onclick={reset}>Cancel</button>
      <button class="primary" disabled={busy} onclick={() => submit(preview!.token)}>Apply retention</button>
    </div>
  </dialog>
{/if}
