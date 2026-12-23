import type { Entry } from './types';
import type { Meeting, Turn } from './meetings/ipc';

/** Whether the Edit recording dialog holds text that closing it would lose. */
export function recordingDirty(
  entry: Pick<Entry, 'title' | 'transcript'> | null,
  title: string,
  transcript: string,
) {
  return !!entry && (title !== entry.title || transcript !== (entry.transcript ?? ''));
}

export interface TurnDraft {
  turn: string;
  text: string;
  speaker: string;
  name: string;
}
export function turnDirty(
  draft: TurnDraft | null,
  turns: Pick<Turn, 'id' | 'text' | 'speaker_id'>[],
  nameOf: (speaker: string) => string,
) {
  const saved = turns.find((turn) => turn.id === draft?.turn);
  return (
    !!draft &&
    !!saved &&
    (draft.text !== saved.text || draft.speaker !== saved.speaker_id || draft.name !== nameOf(draft.speaker))
  );
}
export function detailsDirty(
  meeting: Pick<Meeting, 'title' | 'meeting_date'> | undefined,
  title: string | undefined,
  date: string | undefined,
) {
  return (
    !!meeting &&
    ((title !== undefined && title !== meeting.title) ||
      (date !== undefined && date !== (meeting.meeting_date?.value ?? '')))
  );
}
/** Speaker names that were typed but not saved, by speaker. */
export function changedNames(drafts: Record<string, string>, speakers: { id: string; name: string }[]) {
  return speakers
    .filter((speaker) => drafts[speaker.id] !== undefined && drafts[speaker.id] !== speaker.name)
    .map((speaker) => ({ speaker: speaker.id, name: drafts[speaker.id] }));
}
