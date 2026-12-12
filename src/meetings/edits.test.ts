import { expect, it } from 'vitest';
import { turnEdit } from './edits';
import type { Turn } from './ipc';

it('keeps underlying speaker assignments when editing merged turns', () => {
  for (const speaker of [null, 'C']) {
    const turn = {
      id: 'turn',
      speaker_id: 'B',
      original_speaker_id: 'A',
      correction: { text: null, speaker },
    } as Turn;
    expect(turnEdit(turn, 'edited', 'B', 'Taylor', 'B')).toMatchObject({
      correction: { text: 'edited', speaker },
      speaker_name: 'Taylor',
      name_target: 'B',
    });
    expect(turnEdit(turn, 'edited', 'D', 'D', 'D')).toMatchObject({ correction: { speaker: 'D' } });
  }
});
