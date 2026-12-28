# Fewer steps, fewer surprises

- **Search your history with an assistant.** Get context around a dictation, read several records together and check how much history was eligible. Topic searches now explain the match and favour distinctive words that appear close together.
- **Reconnect an assistant.** After revoking manual access, you can replace the old standard entry when you reconnect. The recording outline now stays around the heart and clear of its label.
- **Connect an assistant.** Settings → MCP can configure Codex, Claude Desktop or Claude Code after you review the file and choose libraries. Other MCP clients can still use manual setup.
- **Unsaved edits are safe.** Closing the recording editor or leaving a meeting with unsaved text now asks before discarding it.
- **Easier setup.** The recorder tells you when an API key is missing and takes you there. The first key you add is used right away.
- **Meetings remember your devices.** Your microphone, system audio and output choices are kept. Meetings use your dictation microphone until you pick another.
- **Retry from the recorder** when a dictation fails, with a note that a charge may apply.
- **Compact view remembers your window.** The full and compact windows each keep their own size and position.
- **Drop an audio file on the recorder** to transcribe it. Your recording shortcut also works while the file picker is open.
- **Paste automatically at cursor** (Windows, off by default): turn it on in Settings → Delivery and Sounds to have finished text pasted into the window you were using when you stopped recording.
- **Copy brief** puts a meeting brief on the clipboard as readable text for an email or document.
- **Slightly faster cleanup.** x-talk connects to your provider while you speak, which saves about a tenth of a second after you stop. Most of the remaining wait is the provider's own processing.
- Navigation icons have labels, and the smallest text is larger.

# Search your conversations

- **Meetings** now searches the entire transcript and current brief. Select a speaker and time in the results to jump to that part of the conversation.
- **Transcripts** shows the words around a match. To also find related ideas in both libraries, download the optional English search model in Settings → General. Search runs locally.
- **Settings → MCP** lets trusted local assistants search and read titles and text in selected libraries and count phrases. Access starts off. A client can send results to an external model. Revoke access at any time. Audio is excluded.
- **This is me** in Manage speakers identifies your own turns for that meeting.
- x-talk now retains the first successful transcription of new dictations, even after edits. Open a transcript to view or delete its original. Deleting the dictation removes it too. Granted assistants can read originals.

# Dictation progress on Windows

- After you stop recording, a blue spinner appears on the taskbar and system tray hearts while x-talk processes your dictation. When processing finishes successfully, a green check mark appears for three seconds.
- You can also follow imports and retries this way. Starting another recording brings back the orange heart immediately.

# Real-time recording through OpenRouter

- **Stream dictation with your OpenRouter key.** Choose OpenRouter under Settings → Providers, set Recording transcription to Real-time, and pick Scribe v2 Realtime or Scribe v3 Live. You get the same live preview as with ElevenLabs.
- OpenRouter's real-time service is an alpha: it may change, and your account may need access. Each recording stops automatically after 29 minutes, vocabulary hints are not sent while streaming, and OpenRouter bills each session by the hour from connection.
- Imports and retries keep using the batch model you selected.

# Mac recording and API key fixes

- Replacing a Mac API key now updates the saved entry in place. A failed replacement leaves the previous key available. New requests use the updated key as soon as the save succeeds.
- Mac meeting preview waits for microphone permission and resumes the meters after approval. If you pressed Record before granting access, press it again to start.
- Mac meetings now warn after ten consecutive seconds of digital silence from system audio, even if sound was playing earlier. Muting or switching devices resets the timer.
- On both platforms, Settings warns about the additional cost of Scribe vocabulary hints through OpenRouter.

# Always show effects

- **Keep x-talk's animations when your system reduces motion.** Turn on Settings → General → Always show effects to get the pointer star trail, the orb's sparkle and other animations even with Reduce Motion (macOS) or animation effects off (Windows). It is off by default and changes nothing outside x-talk.

# OpenRouter for dictation and cleanup

- **Use one OpenRouter key for dictation and cleanup.** Add it under Settings → API Keys, then choose OpenRouter under Providers and Transformation.
- **Dictation models:** GPT Transcribe, Whisper Large v3, Whisper 1 and ElevenLabs Scribe v2. **Cleanup models:** GPT-6 Luna and GPT-6.2 Sol.
- Uploads through OpenRouter are limited to 25 MB, so very long recordings need compression or a direct provider.
- Real-time recording still needs an ElevenLabs key, and meetings still use AssemblyAI and OpenAI directly.
- OpenRouter passes your audio and text to the provider behind the model you pick. Their retention policies apply, and your OpenRouter privacy settings control which providers are allowed.

# x-talk for Mac (new, Apple Silicon)

x-talk now runs on Apple Silicon Macs with macOS 14.2 or later: dictation, imports, playback, sounds, shortcuts, the menu bar icon, start at login, in-app updates, and meeting recording with your microphone and system audio. Windows behavior is unchanged.

- **Download `x-talk_<version>_aarch64.dmg`** and drag x-talk into Applications. Intel Macs aren't supported.
- **First launch needs one approval.** The Mac app isn't signed with an Apple Developer ID or notarized. Open it once, click Done, then go to System Settings → Privacy & Security and click **Open Anyway**. Don't turn off Gatekeeper.
- **macOS asks for Microphone access** when you first record (allow it, then start again), and for **system audio recording** when a meeting first records system audio.
- **Shortcuts are Control+Option+Space and Control+Option+Escape** on a Mac, shown with Mac symbols. Manual entry accepts Cmd, Option and Control.
- Keys are stored in your login keychain; recordings live in `~/Library/Application Support/com.xander.xtalk`.

**Mac support is new and lightly tested.** Dictation, shortcuts, sounds, meeting recording with system audio and playback, the menu bar icon, the Dock, Quit and start at login were checked by hand on one Apple Silicon Mac. Bluetooth headsets, switching audio devices mid-meeting, imports and in-app updates haven't been checked on a Mac yet. Because the app is only ad-hoc signed, macOS may ask again for microphone, system audio or Keychain access after an update. Please report problems with your macOS version and Mac model.

# Dictation feedback and responsiveness

- The silver-blue heart turns orange and gains two bright glints when recording. Look for it in the taskbar, tray and recorder navigation.
- The pointer leaves a brief trail of gold and blue stars. The trail follows your reduced motion preference.
- With automatic copying on, listen for a success sound when each selected result reaches the clipboard. A failed copy plays the error sound instead. Use Copy to get the saved text.
- After about five seconds without microphone signal, x-talk warns you once in the app and tray and plays a short sound. Check mute and the selected input. Recording continues and the warning clears when the signal returns.
- Stop shows processing sooner. Cleaned text appears faster, and long transcripts take less work to display.

# Safer audio retention and meeting edits

- Preview how many recordings and audio files a new retention limit would remove. Apply the change only when you're ready. Dictation and Meetings have separate limits.
- Re-import a meeting whose audio expired to restore the sound after confirmation. The audio counts as newly retained. Your transcript, edits, brief and meeting date stay in place, with no new transcription request.
- If the clipboard is busy, use Copy on the recorder to get your saved text. Successful retries stay successful when older job history expires.
- Editing a turn's wording preserves its speaker when you undo a merge. Saving a date alone keeps a newly generated meeting title.
- Meeting processing resumes after a failed update. The recorder stops polling for meeting status while idle.

# x-talk: audible failures, faster libraries, safer long recordings

This release fixes long real-time recordings, makes failures audible when x-talk is in the tray, and tightens privacy and the release pipeline.

- **Long real-time recordings keep their transcript.** Recordings past roughly 47 minutes on a stereo microphone no longer fail validation after the transcript was already streamed.
- **You can hear when something goes wrong.** If a shortcut or tray action can't start, or processing fails, x-talk plays a short attention sound and the tray tooltip points you to the window. Turn it off under Delivery and Sounds → Something went wrong.
- **Retry transcription asks first** when it would replace an existing transcript, including your edits.
- **Large libraries stay quick.** Finishing a recording no longer rescans the whole library, and old finished job records are pruned.
- **Clear All clears more.** It also removes old database backups left by upgrades, and deleted text is overwritten in the database.
- **Start at login is off for new installations.** Existing installations keep their setting.
- Missing-key messages now point to Settings → API Keys. The recorder uses less CPU while idle.

After this update the local database cannot be opened by older x-talk versions.

# Recording indicators and clearer provider errors

Dictation and meeting recordings now show an orange Windows taskbar/tray icon and a Recording window title. The normal appearance returns when capture ends. Provider HTTP errors identify the provider, transcription or transformation stage, status, and available error detail, with guidance for exhausted credits and account access.

# Meeting capture recovery

Save or discard a meeting normally after a device failure or the recording duration limit. Repeated playback failures each display their own error toast. Canceling an audio download does not report it as saved.

# Stable meeting recorder layout

The recording circle and audio controls stay in place when the recording notice disappears.

# Responsive meeting activity and compact JSON

Meetings now use dictation’s frequency-driven animation, responding to either audio source. The recording notice clears the full ray boundary. Default JSON copies preserve complete turns with less repetition; Copy detailed JSON retains word-level audit evidence. Meeting dates can be unknown and distinguish user-entered dates from recording timestamps. New AI briefs are instructed to preserve tentative statements and contradictions, and include validated summary citations.

# A more compact meeting recorder

Import recordings from either recorder mode, with import, mode selection and shortcuts sharing one footer. Meeting activity animates separate pink microphone and gold system-audio rays. Silent meters show −60 dBFS, and the recording notice sits below the orb. After Stop, choose New recording or Open meeting. Compatible audio devices can be switched during capture; incompatible selections preserve the current device and explain the limitation.

# Device levels and responsive recording

Meeting mode now shows live device meters before recording, without saving audio. Peak meters use a decibel scale and hold short peaks so quieter signals remain visible. Disabled controls use the forbidden cursor, the recorder scales with available space, and Meetings shares Transcripts’ pagination controls. Normal Stop also bounds both source tracks to the same session duration.

# One recorder, two modes

Switch between Dictation and Meeting on the recorder. Meeting capture uses a pink-and-gold orb, device selection, live levels and microphone/system mute controls. Transcripts and Meetings now have separate library icons below the navigation divider.

Meeting brief and transcript cards scroll internally, keeping the full-width audio player and review tabs visible. A pencil beside the speaker name opens turn editing; Save applies text, speaker assignment and name changes together.

Compatible imports skip unnecessary audio encoding. Imports create processing cards immediately and continue across navigation. Settings displays the full version and source revision. Meeting retention, gold save/error toasts and animated processing indicators remain available.

Record a meeting using your microphone and system audio, or import an audio or video file. Video imports save only the extracted audio. AssemblyAI provides speaker-labelled transcripts and OpenAI Luna produces the meeting brief. Add both provider keys in Settings.

Review briefs and timestamped transcripts, name or merge speakers, correct individual turns, and copy the complete meeting as JSON. Download retained audio when needed. Live meeting audio is compressed locally to keep retained recordings manageable. Meeting audio retention is separate from dictation and defaults to the latest 50 recordings; transcripts and briefs remain until explicitly deleted.

Meeting recording supports Start and Stop, source muting, compact controls, and tray access. Use headphones to avoid duplicate speaker pickup; echo cancellation is not included. Existing dictation remains available.

Download the `x-talk_<version>_x64-setup.exe` asset for Windows x64, or `x-talk_<version>_aarch64.dmg` for Apple Silicon Macs (macOS 14.2 or later). Add your own provider key under Settings → API Keys; provider usage is billed separately. Installers and signed updates are available from the public GitHub releases.

**The Windows publisher is still unsigned.** Updater signatures protect updates but do not remove unknown-publisher or SmartScreen warnings. WebView2 is required; the installer can download it if missing. Do not disable Windows security protections.

History and diagnostics stay local. Audio goes to your chosen speech provider; transformation sends text to its provider. The Mac app is not Apple-signed or notarized; approve its first launch in System Settings → Privacy & Security instead of disabling Gatekeeper. Microphone, shortcut, and speaker behavior varies by device. Use headphones or disable start cues to avoid speaker pickup. OpenAI, ElevenLabs, and the AssemblyAI/Luna meeting workflow have live checks; other providers still need live acceptance.

Original x-talk material is Apache-2.0. The release includes dependency notices/sources and the exact source/build recipe for its separate LGPL FFmpeg executables. Verify downloads against SHA256SUMS.txt.
