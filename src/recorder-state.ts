import type {Entry,Job} from './types';
export type OrbPhase = 'idle'|'recording'|'transcribing'|'transforming'|'complete'|'canceling';
export const activeJob = (jobs:Job[]) => jobs.find(j=>['queued','running','canceling'].includes(j.status));
export function recorderPhase(active:boolean, jobs:Job[], operationStage:string|null|undefined, celebrating:boolean):OrbPhase {
 if(active)return 'recording';
 const job=activeJob(jobs);
 if(job?.status==='canceling')return 'canceling';
 const stage=job?.stage??operationStage;
 if(stage==='transforming')return 'transforming';
 if(job||stage)return 'transcribing';
 return celebrating?'complete':'idle';
}
/** What can be done about the latest job when it did not finish. */
export interface Recovery {title:string;warning:string;action:'transcribe'|'transform'|'resume'|null}
export function recovery(job:Job,entry:Pick<Entry,'audio'|'transcript'>|null):Recovery|null {
 if(!['failed','unknown','paused'].includes(job.status))return null;
 const cleaning=job.stage==='transforming';
 const stage=cleaning?'Transformation':'Transcription';
 if(job.status==='paused')return {title:`${stage} paused`,warning:'Resume continues the saved work.',action:'resume'};
 const possible=cleaning?!!entry?.transcript:!!entry?.audio;
 const saved=cleaning?'Your transcript is saved.':'Your recording is saved.';
 if(!possible)return {title:`${stage} failed`,warning:cleaning?'':'The original audio is no longer kept, so it cannot be retried.',action:null};
 return {
  title:job.status==='unknown'?`${stage} response lost`:`${stage} failed`,
  warning:job.status==='unknown'
   ?`${saved} The first request may already have been charged. Retrying may charge you again.`
   :`${saved} Retrying sends it to your provider again, so a charge may apply.`,
  action:cleaning?'transform':'transcribe',
 };
}
/** A completion is a newly observed successful job, never startup history or a partial stage. */
export function newCompletion(previous:Map<string,string>, jobs:Job[]):string|null {
 return [...jobs].reverse().find(j=>j.status==='complete'&&j.delivery!=='copy_failed'&&previous.has(j.id)&&previous.get(j.id)!=='complete')?.id??null;
}
