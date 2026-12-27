<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { api, message } from './ipc';
  import { updateStatus } from './updates';
  import type { UpdateStatus } from './types';
  import type { AppState, Entry, Playback } from './types';
  import Icon from './components/Icon.svelte';
  import Recorder from './components/Recorder.svelte';
  import Meetings from './components/meetings/Meetings.svelte';
  import MeetingCapture from './components/meetings/MeetingCapture.svelte';
  import MeetingImport from './components/meetings/MeetingImport.svelte';
  import { captureStatus } from './meetings/ipc';
  import RecordingsTable from './components/RecordingsTable.svelte';
  import CopyButton from './components/CopyButton.svelte';
  import OriginalText from './components/OriginalText.svelte';
  import SettingsView from './components/Settings.svelte';
  import { settingsWriter, nextTheme, missingKeys, missingMeetingKeys, providerList } from './settings';
  import { recovery } from './recorder-state';
  import { recordingDirty } from './drafts';
  import { refreshQueue } from './refresh';
  import ToastHost from './components/ToastHost.svelte';
  import RecordingOutline from './components/RecordingOutline.svelte';
  import { notify } from './notifications';
  import { formatShortcut, shortcutTitle } from './shortcuts';
  let recorderMode = $state<'dictation' | 'meeting'>('dictation');
  let meetingBusy = $state(false);
  let meetingImport = $state(false),
    meetingId = $state<string | null>(null);
  async function openMeeting(id: string) {
    meetingId = id;
    await navigate('meetings');
  }
  $effect(() => {
    if ($captureStatus?.id) recorderMode = 'meeting';
    else if (snapshot?.capture.active) recorderMode = 'dictation';
  });
  import Heart from './components/Heart.svelte';
  import { sparkleTrail } from './sparkle-trail';
  let snapshot = $state<AppState | null>(null);
  let latest = $state<Entry | null>(null);
  let spectrum = $state<number[]>([]);
  let selected = $state<Entry | null>(null);
  let view = $state('record');
  let error = $state('');
  let notice = $state('');
  let busy = $state(false);
  let captureBusy = $state(false);
  let loading = $state(true);
  let settingsView = $state<SettingsView>();
  let settingsSection = $state('General');
  let meetingsView = $state<Meetings>();
  let importing = $state(false);
  let dropping = $state(false);
  let pendingAction: (() => void | Promise<void>) | null = null;
  let confirm = $state<
    'delete' | 'clear' | 'quit' | 'discard' | 'edit' | 'text' | 'unsaved' | 'retry' | null
  >(null);
  let title = $state('');
  let transcript = $state('');
  let textKind = $state<'transcript' | 'transformed'>('transcript');
  let dialog = $state<HTMLDialogElement>();
  let closingEdit = $state(false);
  const editDirty = $derived(confirm === 'edit' && recordingDirty(selected, title, transcript));
  let clock = $state(Date.now());
  let refreshKey = $state(0);
  let compact = $state(false);
  let fullscreen = $state(false);
  let prefersDark = $state(false);
  let playback = $state<Playback | null>(null);
  const recording = $derived((!!snapshot?.capture.active && !snapshot.capture.finalizing) || !!$captureStatus?.active);
  let hasPending = $derived(
    snapshot?.jobs.some((j) => ['queued', 'running', 'canceling', 'paused', 'unknown'].includes(j.status)) ??
      false,
  );
  let paused = $derived(snapshot?.jobs.filter((j) => ['paused', 'unknown'].includes(j.status)) ?? []);
  let acknowledgedCopy = $state('');
  let latestJob = $derived(
    snapshot?.jobs.filter((j) => j.entry_id === latest?.id).sort((a, b) => b.seq - a.seq)[0],
  );
  let recover = $derived(latestJob ? recovery(latestJob, latest) : null);
  let missing = $derived(snapshot ? missingKeys(snapshot) : []);
  let missingForMeetings = $derived(snapshot ? missingMeetingKeys(snapshot.credentials) : []);
  let editPending = $derived(
    snapshot?.jobs.some(
      (j) =>
        j.entry_id === selected?.id &&
        ['queued', 'running', 'canceling', 'paused', 'unknown'].includes(j.status),
    ) ?? false,
  );
  let elapsed = $derived(
    snapshot?.capture.started ? (clock - Date.parse(snapshot.capture.started)) / 1000 : 0,
  );
  let theme = $derived(snapshot?.settings.theme ?? 'system');
  let dark = $derived(theme === 'night' || (theme === 'system' && prefersDark));
  $effect(() => {
    // Read by the reduced-motion rules in the stylesheets and by motion.ts.
    if (snapshot?.settings.always_show_effects) document.documentElement.dataset.effects = 'always';
    else delete document.documentElement.dataset.effects;
  });
  $effect(() => {
    if (confirm && dialog && !dialog.open) dialog.showModal();
  });
  $effect(() => {
    if (!snapshot?.capture.active) return;
    clock = Date.now();
    const timer = setInterval(() => (clock = Date.now()), 250);
    return () => clearInterval(timer);
  });
  $effect(() => {
    if (notice) {
      notify(notice);
      notice = '';
    }
  });
  $effect(() => {
    if (error) notify(error, true);
  });
  const readUpdates = refreshQueue(async (full) => {
    try {
      const [state, progress] = await Promise.all([
        full || !snapshot ? api.state() : Promise.resolve(null),
        api.progress(),
      ]);
      const base = state ?? snapshot;
      if (base)
        snapshot = {
          ...base,
          jobs: progress.jobs,
          capture: progress.capture,
          playing: progress.playback?.id ?? null,
          diagnostics: progress.diagnostics,
          operation_busy: progress.operation_busy,
          operation_stage: progress.operation_stage,
        };
      latest = progress.latest;
      playback = progress.playback;
      refreshKey++;
    } catch (e) {
      error = message(e);
    } finally {
      loading = false;
    }
  });
  function refresh() {
    return readUpdates(true);
  }
  function refreshProgress() {
    return readUpdates(false);
  }
  async function run(work: () => Promise<unknown>, success = '', reload = true) {
    error = '';
    notice = '';
    busy = true;
    try {
      await work();
      notice = success;
      if (reload) await refresh();
      return true;
    } catch (e) {
      error = message(e);
      return false;
    } finally {
      busy = false;
    }
  }
  async function copyOutput(id: string, kind: string) {
    const job = latestJob;
    // Copy only touches the clipboard. Avoid reloading devices and credentials.
    const ok = await run(() => api.copy(id, kind), 'Copied', false);
    if (
      ok &&
      job?.entry_id === id &&
      job.delivery === 'copy_failed' &&
      kind === (job.delivery_kind ?? (latest?.transformed ? 'transformed' : 'transcript'))
    )
      acknowledgedCopy = job.id + kind;
    return ok;
  }
  async function control(action: string) {
    error = '';
    captureBusy = true;
    try {
      await api.capture(action);
      await refreshProgress();
    } catch (e) {
      error = message(e);
    } finally {
      captureBusy = false;
    }
  }
  const write = settingsWriter(
    async () => (await api.state()).settings,
    api.settings,
    async (saved) => {
      await refresh();
      if (snapshot && snapshot.settings.revision <= saved.revision)
        snapshot = { ...snapshot, settings: saved };
    },
  );
  function guard(action: () => void | Promise<void>) {
    if (editDirty) closingEdit = true;
    else if (settingsView?.isDirty() || meetingsView?.isDirty()) {
      pendingAction = action;
      confirm = 'unsaved';
    } else void action();
  }
  async function continueNavigation(save: boolean) {
    error = '';
    const editor = settingsView ?? meetingsView;
    if (save && !(await editor?.saveAll())) {
      error = 'Could not save your changes. Keep editing to fix the problem.';
      return;
    }
    if (!save) editor?.discardAll();
    const action = pendingAction;
    pendingAction = null;
    confirm = null;
    await action?.();
  }
  /** Escape, the close button and the backdrop must not drop typed text without asking. */
  function dismiss(event?: Event) {
    if (!editDirty) {
      confirm = null;
      return;
    }
    event?.preventDefault();
    closingEdit = true;
    // A repeated Escape closes the dialog even though its cancel event was refused.
    if (dialog && !dialog.open) dialog.showModal();
  }
  function recoverLatest() {
    const job = latestJob,
      entry = latest;
    if (!job || !entry || !recover?.action) return;
    if (recover.action === 'resume') void run(() => api.recover([job.id], false));
    else if (recover.action === 'transform') void run(() => api.retry(entry, 'transform'));
    else retryTranscription(entry);
  }
  async function importAudio(path: string | null = null) {
    if (importing) return;
    importing = true;
    error = '';
    try {
      await api.import(path);
      await refresh();
    } catch (e) {
      error = message(e);
    } finally {
      importing = false;
    }
  }
  async function navigate(next: string) {
    if (compact && next !== 'record') {
      if (!(await run(() => api.windowMode('full')))) return;
      compact = false;
    }
    view = next;
    if (next === 'settings') await refresh();
  }
  function openKeys() {
    if (view === 'settings') settingsView?.openSection('API Keys');
    else go('settings', 'API Keys');
  }
  function go(next: string, section = 'General') {
    guard(() => {
      meetingId = null;
      settingsSection = section;
      return navigate(next);
    });
  }
  type WindowMode = 'compact' | 'full' | 'fullscreen';
  async function setMode(next: WindowMode) {
    if (await run(() => api.windowMode(next))) {
      if (next === 'fullscreen') fullscreen = !fullscreen;
      else {
        compact = next === 'compact';
        fullscreen = false;
        if (compact) view = 'record';
      }
    }
  }
  function mode(next: WindowMode) {
    if (next === 'compact') guard(() => setMode(next));
    else void setMode(next);
  }
  async function toggleTheme() {
    await run(() => write((s) => ({ ...s, theme: nextTheme(s.theme) })));
  }
  function edit(entry: Entry) {
    selected = entry;
    title = entry.title;
    transcript = entry.transcript ?? '';
    closingEdit = false;
    confirm = 'edit';
  }
  function remove(entry: Entry) {
    selected = entry;
    confirm = 'delete';
  }
  function retryTranscription(entry: Entry) {
    if (entry.transcript?.trim()) {
      selected = entry;
      confirm = 'retry';
    } else void run(() => api.retry(entry, 'transcribe'));
  }
  function inspect(entry: Entry, kind: 'transcript' | 'transformed') {
    selected = entry;
    textKind = kind;
    confirm = 'text';
  }
  onMount(() => {
    void api
      .windowMode('current')
      .then((current) => (compact = current === 'compact'))
      .catch(() => (compact = innerWidth <= 500 && innerHeight <= 450));
    const canDrop = () => view === 'record' && recorderMode === 'dictation' && !confirm && !meetingImport;
    const media = matchMedia('(prefers-color-scheme: dark)');
    prefersDark = media.matches;
    const changed = (e: MediaQueryListEvent) => (prefersDark = e.matches);
    media.addEventListener('change', changed);
    void api
      .updateStatus()
      .then(updateStatus.set)
      .catch(() => undefined);
    const subscriptions = [
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        dropping = canDrop() && (payload.type === 'enter' || payload.type === 'over');
        if (payload.type !== 'drop' || !canDrop()) return;
        if (payload.paths.length !== 1) notify('Drop one audio file at a time.', true);
        else void importAudio(payload.paths[0]);
      }),
      listen<number[]>('capture-spectrum', (e) => (spectrum = e.payload)),
      listen<UpdateStatus>('update-changed', (e) => updateStatus.set(e.payload)),
      listen('state-changed', refreshProgress),
      listen('configuration-changed', refresh),
      listen('quit-requested', () =>
        guard(() => {
          confirm = 'quit';
        }),
      ),
      listen('playback-error', (e) => notify(message(e.payload), true)),
    ];
    void refresh();
    let polling = false;
    const timer = setInterval(async () => {
      if (!playback || polling) return;
      polling = true;
      try {
        playback = await api.playbackState();
      } catch {
        /* The ordinary state refresh reports connection errors. */
      } finally {
        polling = false;
      }
    }, 250);
    return () => {
      clearInterval(timer);
      media.removeEventListener('change', changed);
      for (const p of subscriptions) void p.then((unlisten) => unlisten());
    };
  });
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === 'Escape' && fullscreen && !confirm) void mode('fullscreen');
  }}
/>
<div
  class="app"
  role="region"
  aria-label="x-talk workspace"
  use:sparkleTrail
  data-theme={dark ? 'night' : 'day'}
  class:compact
>
  <nav class="nav-rail" aria-label="Main navigation">
    <button
      class="rail-home"
      class:chosen={view === 'record'}
      class:live={recording}
      onclick={() => go('record')}
      aria-label="Recorder"
      title="Recorder"
      aria-current={view === 'record' ? 'page' : undefined}
      ><span class="recorder-icon"><Heart {recording} size={36} />{#if recording}<RecordingOutline />{/if}</span>
      <span class="rail-label">Recorder</span></button
    >
    <div class="rail-divider"></div>
    <button
      class="rail-button"
      class:chosen={view === 'recordings'}
      onclick={() => go('recordings')}
      aria-label="Transcripts"
      title="Transcripts"
      aria-current={view === 'recordings' ? 'page' : undefined}><Icon name="list" /><span class="rail-label">Transcripts</span></button
    >
    <button
      class="rail-button"
      class:chosen={view === 'meetings'}
      onclick={() => go('meetings')}
      aria-label="Meetings"
      title="Meetings"
      aria-current={view === 'meetings' ? 'page' : undefined}><Icon name="grid" /><span class="rail-label">Meetings</span></button
    >
    <button
      class="rail-button"
      class:chosen={view === 'settings'}
      onclick={() => go('settings')}
      aria-label="Settings"
      title="Settings"
      aria-current={view === 'settings' ? 'page' : undefined}><Icon name="gear" /><span class="rail-label">Settings</span></button
    >
    <div class="rail-divider"></div>
    <button
      class="rail-button"
      disabled={!snapshot || busy}
      onclick={() => mode(compact ? 'full' : 'compact')}
      aria-label={compact ? 'Expand workspace' : 'Compact view'}
      title={compact ? 'Expand workspace' : 'Compact view'}><Icon name="compact" /></button
    >
    <button
      class="rail-button"
      disabled={!snapshot || busy}
      onclick={() => mode('fullscreen')}
      aria-label={fullscreen ? 'Exit full screen' : 'Full screen'}
      title={fullscreen ? 'Exit full screen' : 'Full screen'}><Icon name="fullscreen" /></button
    >
    <div class="rail-bottom">
      <button
        class="rail-button"
        disabled={!snapshot || busy}
        onclick={toggleTheme}
        aria-label={`Theme: ${theme === 'system' ? 'Auto (follow system)' : theme === 'day' ? 'Light' : 'Dark'}`}
        title={`Theme: ${theme === 'system' ? 'Auto (follow system)' : theme === 'day' ? 'Light' : 'Dark'}`}
        ><Icon name={theme === 'system' ? 'auto' : theme === 'day' ? 'sun' : 'moon'} /></button
      ><button
        class="rail-button"
        onclick={() => run(api.repository)}
        aria-label="GitHub repository"
        title="GitHub repository"><Icon name="github" /></button
      >
    </div>
  </nav>
  <div class="main-shell">
    {#if $updateStatus.phase === 'available' && view !== 'settings' && !compact}<div
        class="banner"
        role="status"
      >
        <span>x-talk {$updateStatus.version} is available.</span><button onclick={() => go('settings')}
          >View update</button
        >
      </div>{/if}

    {#if latestJob?.delivery === 'copy_failed' && latest && !snapshot?.capture.active && !$captureStatus?.id}
      {@const kind = latestJob.delivery_kind ?? (latest.transformed ? 'transformed' : 'transcript')}
      {#if acknowledgedCopy !== latestJob.id + kind}
        <div class="banner error" role="alert">
          <span>Saved, but the clipboard was busy. Paste may still use older text.</span>
          <button disabled={busy} onclick={() => copyOutput(latest!.id, kind)}
            >Copy {kind === 'transformed' ? 'transformed text' : 'transcript'}</button
          >
        </div>
      {/if}
    {/if}
    {#if snapshot?.capture.active && snapshot.capture.mic_quiet && !snapshot.capture.finalizing}
      <div class="banner error mic-warning" role="alert">
        {compact ? 'No mic signal. Check mute.' : 'No microphone signal. Check mute or the selected input. Recording continues.'}
      </div>
    {/if}
    {#if view === 'record' && snapshot && (recorderMode === 'dictation' ? missing.length : missingForMeetings.length && !compact)}<div
        class="banner setup"
        role="status"
      >
        <span
          >{#if recorderMode === 'meeting'}Meetings need {providerList(missingForMeetings)} to create the transcript
            and brief. You can record now; processing starts when the {missingForMeetings.length > 1
              ? 'keys are'
              : 'key is'} added.{:else if Object.values(snapshot.credentials).some(Boolean)}Dictation is set to use {providerList(
              missing,
            )}, but no key is saved for {missing.length > 1 ? 'them' : 'it'}.{:else}<strong
              >Add an API key to start dictating.</strong
            > A key from OpenAI, OpenRouter or another speech provider works. They bill you directly.{/if}</span
        ><button class="primary" onclick={openKeys}>Add API key</button>
      </div>{/if}
    {#if snapshot?.capture.error && (snapshot.capture.error.category !== 'missing_key' || (missing.length && !(view === 'record' && recorderMode === 'dictation')))}<div
        class="banner error"
        role="alert"
      >
        <span>{snapshot.capture.error.message}</span
        >{#if snapshot.capture.error.category === 'missing_key' && view !== 'settings'}<button onclick={openKeys}
            >Open API Keys</button
          >{/if}
      </div>{/if}
    {#if snapshot?.shortcut_error}<div class="banner error">
        {snapshot.shortcut_error.message} Use the Recorder to record.
      </div>{/if}
    {#each snapshot?.recovery_warnings ?? [] as warning}<div class="banner recovery-warning" role="alert">
        {warning.message}
      </div>{/each}
    {#if paused.length}<section class="recovery">
        <div>
          <strong>{paused.length} interrupted job{paused.length === 1 ? '' : 's'}</strong><small
            >Paused until you resume. Fresh recordings can continue.</small
          >
        </div>
        <button
          disabled={busy || snapshot?.operation_busy || paused.every((j) => j.status === 'unknown')}
          onclick={() =>
            run(() =>
              api.recover(
                paused.filter((j) => j.status === 'paused').map((j) => j.id),
                false,
              ),
            )}>Resume available</button
        ><button class="subtle-button" disabled={busy} onclick={() => (confirm = 'discard')}
          >Discard pending</button
        >
      </section>{/if}
    <MeetingCapture
      {openMeeting}
      visible={view === 'record' && recorderMode === 'meeting' && !!snapshot}
      bind:busy={meetingBusy}
      {compact}
      sources={snapshot?.settings.meeting_sources}
      dictationMicrophone={snapshot?.settings.microphone ?? null}
      saveSources={(sources) => write((s) => ({ ...s, meeting_sources: sources }))}
      dictating={!!snapshot?.capture.active || !!snapshot?.operation_busy}
    />
    {#if loading}<main class="empty">Opening your workspace…</main>
    {:else if !snapshot}<main class="empty">
        <h1>Could not connect to x-talk</h1>
        <p>{error || 'Open this interface through the desktop application.'}</p>
        <button onclick={refresh}>Retry connection</button>
      </main>
    {:else if view === 'record'}
      {#if recorderMode === 'dictation'}<Recorder
          {spectrum}
          {snapshot}
          entry={latest}
          {elapsed}
          {captureBusy}
          {busy}
          {compact}
          {control}
          copy={copyOutput}
        />{/if}
      {#if recorderMode === 'dictation' && recover && !snapshot.capture.active && !snapshot.operation_busy}<div
          class="home-job-error stage-error"
          role="alert"
        >
          <div>
            <strong>{recover.title}</strong>{#if latestJob?.error}<p>{latestJob.error.message}</p>{/if}
            <p>{recover.warning}</p>
          </div>
          <div class="actions">
            {#if latestJob?.error?.category === 'missing_key'}<button onclick={openKeys}>Open API Keys</button
              >{/if}{#if recover.action}<button disabled={busy} onclick={recoverLatest}
                ><Icon name="retry" size={14} />{recover.action === 'resume' ? 'Resume' : 'Retry'}</button
              >{/if}<button class="subtle-button" onclick={() => go('recordings')}>View recording</button>
          </div>
        </div>{/if}
    {:else if view === 'recordings'}<RecordingsTable
        {snapshot}
        {refreshKey}
        {busy}
        {run}
        {retryTranscription}
        {edit}
        {remove}
        clearAll={() => {
          error = '';
          confirm = 'clear';
        }}
        {inspect}
        {playback}
      />
    {:else if view === 'meetings'}<Meetings
        bind:this={meetingsView}
        {guard}
        {openKeys}
        initialId={meetingId}
        {playback}
        refreshPlayback={refreshProgress}
        {recording}
        captureBusy={!!snapshot?.capture.active || !!$captureStatus?.id}
      />
    {:else}<SettingsView
        bind:this={settingsView}
        initialSection={settingsSection}
        {snapshot}
        {write}
        {refresh}
        {guard}
      />
    {/if}
    {#if view === 'record' && snapshot}<div class="recorder-bottom">
        <button
          class="import-footer"
          title={recorderMode === 'dictation' ? 'Choose a file, or drop one on the recorder' : undefined}
          disabled={busy ||
            importing ||
            snapshot.operation_busy ||
            !!snapshot.capture.active ||
            !!$captureStatus?.id ||
            meetingBusy}
          onclick={() => (recorderMode === 'dictation' ? importAudio() : (meetingImport = true))}
          ><Icon name="upload" size={13} />Import audio</button
        >
        <div class="recorder-modes" role="group" aria-label="Recording mode">
          {#each ['dictation', 'meeting'] as mode}<button
              class:selected={recorderMode === mode}
              aria-pressed={recorderMode === mode}
              disabled={!!snapshot.capture.active ||
                !!snapshot.capture.finalizing ||
                snapshot.operation_busy ||
                !!$captureStatus?.id ||
                meetingBusy}
              onclick={() => (recorderMode = mode as 'dictation' | 'meeting')}
              >{mode === 'dictation' ? 'Dictation' : 'Meeting'}</button
            >{/each}
        </div>
        <div class="shortcut-hints">
          {#if snapshot.settings.shortcuts.toggle}<span
              ><kbd title={shortcutTitle(snapshot.settings.shortcuts.toggle)}
                >{formatShortcut(snapshot.settings.shortcuts.toggle)}</kbd
              > record / stop</span
            >{/if}{#if snapshot.settings.shortcuts.cancel}<span
              ><kbd title={shortcutTitle(snapshot.settings.shortcuts.cancel)}
                >{formatShortcut(snapshot.settings.shortcuts.cancel)}</kbd
              > cancel</span
            >{/if}
        </div>
      </div>{/if}
  </div>
  {#if dropping}<div class="drop-overlay" aria-hidden="true">
      <Icon name="upload" size={30} /><strong>Drop to transcribe</strong><span
        >WAV, MP3, M4A, AAC or FLAC</span
      >
    </div>{/if}
  {#if meetingImport}<MeetingImport
      close={() => (meetingImport = false)}
      created={(id) => openMeeting(id)}
    />{/if}
  <ToastHost />
  {#if confirm}<dialog
      bind:this={dialog}
      class="modal"
      class:wide={confirm === 'edit' || confirm === 'text'}
      aria-labelledby="dialog-title"
      oncancel={dismiss}
      onclose={() => dismiss()}
    >
      <div class="dialog-heading">
        <h2 id="dialog-title">
          {confirm === 'edit'
            ? 'Edit recording'
            : confirm === 'text'
              ? textKind === 'transcript'
                ? 'Transcript'
                : 'Transformed output'
              : confirm === 'delete'
                ? 'Delete this recording?'
                : confirm === 'clear'
                  ? 'Clear all recordings?'
                  : confirm === 'discard'
                    ? 'Discard interrupted work?'
                    : confirm === 'unsaved'
                      ? 'Save your changes?'
                      : confirm === 'retry'
                        ? 'Replace this transcript?'
                        : 'Quit x-talk?'}
        </h2>
        <button class="icon-button" onclick={() => dismiss()} aria-label="Close dialog"
          ><Icon name="close" size={18} /></button
        >
      </div>
      {#if confirm === 'edit' && selected}<form
          onsubmit={(e) => {
            e.preventDefault();
            void run(
              () => api.editRecording(selected!, title, selected!.subtitle, transcript),
              'Recording saved',
            ).then((saved) => {
              if (saved) confirm = null;
            });
          }}
        >
          <label>Title<input bind:value={title} maxlength="500" required /></label><label
            >Transcript<textarea rows="8" bind:value={transcript} disabled={editPending} maxlength="1000000"
            ></textarea></label
          >
          {#if closingEdit && editDirty}<p class="banner unsaved" role="alert">
              Your changes are not saved yet.
            </p>{/if}
          <p class="help">
            {editPending
              ? 'Finish or discard pending work before editing the transcript.'
              : 'Editing the transcript preserves previous transformed output and marks it out of date. Retry transformation to refresh it.'}
          </p>
          <div class="actions dialog-actions">
            {#if closingEdit && editDirty}<button type="button" onclick={() => (closingEdit = false)}
                >Keep editing</button
              >{/if}<button type="button" onclick={() => (confirm = null)}
              >{editDirty ? 'Discard changes' : 'Cancel'}</button
            ><button
              class="primary"
              disabled={busy}>Save changes</button
            >
          </div>
        </form>
      {:else if confirm === 'text' && selected}<div class="text-heading">
          <p class="muted">{selected.title}</p>
          <CopyButton
            available={!!selected[textKind]}
            label="Copy full text"
            copy={() => run(() => api.copy(selected!.id, textKind), 'Copied')}
          />
        </div>
        <div
          class="output full-text"
          role="textbox"
          aria-label="Full saved text"
          aria-readonly="true"
          aria-multiline="true"
          tabindex="0"
        >
          {selected[textKind]}
        </div>
        {#if textKind === 'transcript'}<OriginalText bind:entry={selected} {busy} {run} />{/if}
      {:else if confirm === 'unsaved'}<p>
          You have unsaved text changes. Save them before leaving this view?
        </p>
        <div class="actions dialog-actions">
          <button
            onclick={() => {
              confirm = null;
              pendingAction = null;
            }}>Keep editing</button
          ><button disabled={busy} onclick={() => continueNavigation(false)}>Discard changes</button><button
            class="primary"
            disabled={busy}
            onclick={() => continueNavigation(true)}>Save and continue</button
          >
        </div>
      {:else if confirm === 'retry' && selected}<p>
          Retrying sends the audio to your transcription provider again, so a charge may apply. The new
          transcript replaces the saved one, including any edits you made. The transformed output is kept and
          marked out of date.
        </p>
        <div class="actions dialog-actions">
          <button onclick={() => (confirm = null)}>Keep transcript</button><button
            class="primary"
            disabled={busy}
            onclick={() => {
              void run(() => api.retry(selected!, 'transcribe')).then((started) => {
                if (started) {
                  selected = null;
                  confirm = null;
                }
              });
            }}>Retry transcription</button
          >
        </div>
      {:else if confirm === 'clear'}<p>
          This permanently deletes your entire recordings library and its saved audio, including paused work.
          Search and pagination do not limit this action. Imported source files are preserved.
        </p>
        <div class="actions dialog-actions">
          <button disabled={busy} onclick={() => (confirm = null)}>Cancel</button><button
            class="danger"
            disabled={busy ||
              snapshot?.capture.active ||
              snapshot?.jobs.some((j) => ['queued', 'running', 'canceling'].includes(j.status))}
            onclick={() => {
              void run(api.clearRecordings, 'Recordings cleared').then((cleared) => {
                if (cleared) {
                  selected = null;
                  confirm = null;
                }
              });
            }}>Clear all recordings</button
          >
        </div>
      {:else}{#if confirm !== 'quit' || snapshot?.capture.active || $captureStatus?.id || hasPending}<p>
            {confirm === 'delete'
              ? 'This removes the app-managed audio and all saved text. Your imported source file is preserved.'
              : confirm === 'discard'
                ? 'Saved history and text stay available. Pending work will be discarded and audio retention will apply.'
                : snapshot?.capture.active || $captureStatus?.id
                  ? 'Choose whether to save or discard the active recording. Pending processing will pause after exit.'
                  : 'Pending processing will pause until you explicitly resume it after reopening.'}
          </p>{/if}
        <div class="actions dialog-actions">
          <button onclick={() => (confirm = null)}>Keep working</button>{#if confirm === 'delete'}<button
              class="danger"
              disabled={busy}
              onclick={() => {
                void run(() => api.delete(selected!), 'Recording deleted').then((saved) => {
                  if (saved) {
                    selected = null;
                    confirm = null;
                  }
                });
              }}>Delete recording</button
            >{:else if confirm === 'discard'}<button
              class="danger"
              disabled={busy}
              onclick={() => {
                void run(
                  () =>
                    api.recover(
                      paused.map((j) => j.id),
                      true,
                    ),
                  'Pending work discarded',
                ).then((saved) => {
                  if (saved) confirm = null;
                });
              }}>Discard work</button
            >{:else}{#if snapshot?.capture.active || $captureStatus?.id}<button
                class="danger"
                disabled={busy}
                onclick={() => run(() => api.quit(true))}>Discard and quit</button
              >{/if}<button class="primary" disabled={busy} onclick={() => run(() => api.quit(false))}
              >{snapshot?.capture.active || $captureStatus?.id ? 'Stop and quit' : 'Quit'}</button
            >{/if}
        </div>{/if}
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    </dialog>{/if}
</div>
