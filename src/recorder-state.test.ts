import {describe,it,expect} from 'vitest';
import {newCompletion,recorderPhase,recovery} from './recorder-state';
import type {Job} from './types';
const job=(status:string,stage='transcribing'):Job=>({id:'a',entry_id:'entry',seq:1,kind:'initial',stage,status,remote_id:null,error:null,delivery:'manual_only',eligible:true});
describe('recorder lifecycle',()=>{
 it('keeps the recorder occupied through transformation and cancellation',()=>{
  expect(recorderPhase(false,[job('running','transforming')],null,false)).toBe('transforming');
  expect(recorderPhase(false,[job('canceling','transforming')],null,true)).toBe('canceling');
  expect(recorderPhase(false,[],'importing',false)).toBe('transcribing');
  expect(recorderPhase(true,[],null,true)).toBe('recording');
 });
 it('does not celebrate when automatic delivery failed',()=>{
  const failed={...job('complete','complete'),delivery:'copy_failed'};
  expect(newCompletion(new Map([['a','running']]),[failed])).toBeNull();
 });
 it('celebrates only a newly completed operation, not saved history or an intermediate transcript',()=>{
  expect(newCompletion(new Map(),[job('complete','complete')])).toBeNull();
  expect(newCompletion(new Map([['a','running']]),[job('running','transforming')])).toBeNull();
  expect(newCompletion(new Map([['a','running']]),[job('complete','complete')])).toBe('a');
  expect(newCompletion(new Map([['a','running']]),[job('canceled')])).toBeNull();
  expect(newCompletion(new Map([['a','complete']]),[job('complete','complete')])).toBeNull();
 });
});
describe('recovery on the recorder',()=>{
 const saved={audio:'audio/a.wav',transcript:'Saved words'};
 it('retries the stage that failed and says a charge may apply',()=>{
  expect(recovery(job('failed'),{...saved,transcript:null})).toMatchObject({title:'Transcription failed',action:'transcribe'});
  expect(recovery(job('failed','preparing'),saved)?.action).toBe('transcribe');
  const cleanup=recovery(job('failed','transforming'),saved);
  expect(cleanup).toMatchObject({title:'Transformation failed',action:'transform'});
  expect(cleanup?.warning).toContain('charge may apply');
 });
 it('warns about a second charge when the first outcome is unknown',()=>{
  expect(recovery(job('unknown','transforming'),saved)?.warning).toContain('may already have been charged');
 });
 it('resumes paused work instead of sending it again, and offers nothing it cannot do',()=>{
  expect(recovery(job('paused'),saved)?.action).toBe('resume');
  expect(recovery(job('failed'),{audio:null,transcript:null})?.action).toBeNull();
  for(const status of ['complete','running','canceled','discarded'])expect(recovery(job(status),saved)).toBeNull();
 });
});
