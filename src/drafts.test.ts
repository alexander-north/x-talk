import { describe, expect, it } from 'vitest';
import { changedNames, detailsDirty, recordingDirty, turnDirty } from './drafts';

describe('unsaved edits', () => {
  it('notices recording text that closing the dialog would lose', () => {
    const entry = { title: 'Shopping', transcript: 'Buy pears' };
    expect(recordingDirty(entry, 'Shopping', 'Buy pears')).toBe(false);
    expect(recordingDirty(entry, 'Shopping', 'Buy plums')).toBe(true);
    expect(recordingDirty(entry, 'Groceries', 'Buy pears')).toBe(true);
    expect(recordingDirty({ title: 'Untranscribed', transcript: null }, 'Untranscribed', '')).toBe(false);
    expect(recordingDirty(null, 'x', 'y')).toBe(false);
  });
  it('compares a turn draft with the saved text, speaker and that speaker’s name', () => {
    const turns = [{ id: 't1', text: 'Hello', speaker_id: 'A' }];
    const nameOf = (id: string) => ({ A: 'Robin', B: 'Sam' })[id] ?? id;
    const draft = { turn: 't1', text: 'Hello', speaker: 'A', name: 'Robin' };
    expect(turnDirty(draft, turns, nameOf)).toBe(false);
    expect(turnDirty({ ...draft, text: 'Hello there' }, turns, nameOf)).toBe(true);
    expect(turnDirty({ ...draft, speaker: 'B', name: 'Sam' }, turns, nameOf)).toBe(true);
    expect(turnDirty({ ...draft, name: 'Robyn' }, turns, nameOf)).toBe(true);
    expect(turnDirty({ ...draft, turn: 'replaced', text: 'x' }, turns, nameOf)).toBe(false);
    expect(turnDirty(null, turns, nameOf)).toBe(false);
  });
  it('treats details and speaker names typed back to their saved values as unchanged', () => {
    const meeting = { title: 'Planning', meeting_date: null };
    expect(detailsDirty(meeting, undefined, undefined)).toBe(false);
    expect(detailsDirty(meeting, 'Planning', '')).toBe(false);
    expect(detailsDirty(meeting, 'Plan', undefined)).toBe(true);
    expect(detailsDirty(meeting, undefined, '2026-05-04')).toBe(true);
    const speakers = [
      { id: 'A', name: 'Robin' },
      { id: 'B', name: 'Sam' },
    ];
    expect(changedNames({ A: 'Robin', B: 'Samira', gone: 'x' }, speakers)).toEqual([
      { speaker: 'B', name: 'Samira' },
    ]);
  });
});
