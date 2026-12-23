import {describe,it,expect} from 'vitest';
import {adoptKey,missingKeys,missingMeetingKeys,settingsWriter,nextTheme,textDirty,vocabularyCharge} from './settings';
import type {Settings,Transformation} from './types';
it('shows the appropriate vocabulary price notice only for nonempty Scribe hints', () => {
  const routed = {provider: 'openrouter', context_field: 'keyterms'};
  expect(vocabularyCharge(routed, 'Xander')).toContain('OpenRouter charges extra');
  expect(vocabularyCharge(routed, 'Xander')).not.toContain('20%');
  expect(vocabularyCharge(routed, '  ')).toBe('');
  expect(vocabularyCharge({...routed, context_field: 'prompt'}, 'Xander')).toBe('');
  expect(vocabularyCharge({...routed, provider: 'elevenlabs'}, 'Xander')).toContain('20%');
  expect(vocabularyCharge(undefined, 'Xander')).toBe('');
});
describe('settings persistence',()=>{
 it('serializes rapid changes using fresh revisions without losing independent choices',async()=>{
  let stored={revision:1,theme:'system',topmost:false} as Settings;
  const write=settingsWriter(async()=>({...stored}),async value=>{if(value.revision!==stored.revision)throw Error('stale');stored={...value,revision:value.revision+1};return stored;},async()=>{});
  await Promise.all([write(s=>({...s,theme:'night'})),write(s=>({...s,topmost:true}))]);
  expect(stored).toMatchObject({revision:3,theme:'night',topmost:true});
 });
 it('continues saving after a rejected change',async()=>{
  let stored={revision:1,theme:'system'} as Settings;
  const write=settingsWriter(async()=>stored,async value=>{if(value.theme==='bad')throw Error('invalid');return stored={...value,revision:value.revision+1};},async()=>{});
  await expect(write(s=>({...s,theme:'bad'}))).rejects.toThrow('invalid');await write(s=>({...s,theme:'day'}));expect(stored.theme).toBe('day');
 });
 it('cycles all three appearance choices and distinguishes unsaved text from saved model choices',()=>{
  expect(nextTheme(nextTheme(nextTheme('system')))).toBe('system');expect(nextTheme('system')).toBe('day');expect(nextTheme('day')).toBe('night');
  const base={system:'Clean',user:'{{input}}',model:'old'} as Transformation;
  expect(textDirty({...base,model:'new'},base)).toBe(false);expect(textDirty({...base,user:'Edit {{input}}'},base)).toBe(true);
 });
});
describe('first-run setup',()=>{
 const setup=(credentials:Record<string,boolean>,transform=false,prompt='')=>({credentials,settings:{transform,transcription:{provider:'openai',model:'m',prompt,temperature:null}},transformation:{provider:'openai'}});
 it('names each provider that dictation needs once, and cleanup only when it is on',()=>{
  expect(missingKeys(setup({}))).toEqual(['openai']);
  expect(missingKeys(setup({},true))).toEqual(['openai']);
  expect(missingKeys(setup({openai:true},true))).toEqual([]);
  expect(missingKeys({...setup({openai:true}),transformation:{provider:'anthropic'}})).toEqual([]);
  expect(missingKeys({...setup({openai:true},true),transformation:{provider:'anthropic'}})).toEqual(['anthropic']);
  expect(missingMeetingKeys({openai:true})).toEqual(['assemblyai']);
 });
 it('starts using a first key without replacing a working provider or saved vocabulary',()=>{
  expect(adoptKey('openrouter',setup({}),'')).toEqual({speech:true,text:true});
  expect(adoptKey('elevenlabs',setup({}),'')).toEqual({speech:true,text:false});
  expect(adoptKey('anthropic',setup({}),'')).toEqual({speech:false,text:true});
  expect(adoptKey('openai',setup({}),'')).toEqual({speech:false,text:false});
  expect(adoptKey('openrouter',setup({openai:true}),'')).toEqual({speech:false,text:false});
  expect(adoptKey('openrouter',setup({},false,'Saved name'),'').speech).toBe(false);
  expect(adoptKey('openrouter',setup({}),'Unsaved name').speech).toBe(false);
 });
});
