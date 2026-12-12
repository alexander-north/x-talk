import type { Turn, Edit } from './ipc';

export function turnEdit(turn: Turn, text: string, speaker: string, name: string, currentName: string): Edit {
  // Displayed speaker IDs include merges. Only a deliberate reassignment
  // should write that resolved ID back into an individual turn.
  const changed = speaker !== turn.speaker_id;
  const rename = name !== currentName;
  return {
    kind: 'correct',
    turn: turn.id,
    correction: { text, speaker: changed ? speaker : turn.correction.speaker },
    speaker_name: rename ? name : undefined,
    name_target: rename ? speaker : undefined,
  };
}
