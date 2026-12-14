// STOP suite only. Real Windows capture clock, isolated silence/tone and failed-copy fixtures.
import { browser, $, expect } from '@wdio/globals';
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';

const command = (name,args={}) => browser.execute((n,a)=>window.__TAURI_INTERNALS__.invoke(n,a),name,args);
// Return only the synthetic result category, never unrelated clipboard text.
const clipboard = () => execFileSync('powershell.exe',['-NoProfile','-Command',
  "switch (Get-Clipboard -Raw) { 'Acceptance raw transcript.' {'raw'} 'Acceptance transformed output.' {'cleaned'} default {'other'} }"
],{encoding:'utf8'}).trim();

function sessionLog({directory,session}) {
 return readdirSync(directory).filter(n=>n.endsWith('.log')&&n.includes(session.slice(0,8)))
  .sort().flatMap(n=>readFileSync(path.join(directory,n),'utf8').split('\n'));
}
function sounds(diagnostics) {
 return sessionLog(diagnostics).filter(line=>line.includes('cue_started'))
  .map(line=>line.match(/event="?([a-z_]+)/)?.[1]);
}

describe('Dictation feedback',()=>{
 it('warns once during silence, clears on signal, and distinguishes a failed final copy',async()=>{
  const state=await command('state');
  if(!state.test_providers || process.env.XTALK_E2E_STOP!=='1')throw Error('Requires isolated Stop mode');
  const {pid}=state.diagnostics;
  const title=()=>execFileSync('powershell.exe',['-NoProfile','-Command',
   '(Get-Process -Id '+Number(pid)+').MainWindowTitle'],{encoding:'utf8'});
  const metadataReads=()=>sessionLog(state.diagnostics).filter(line=>line.includes('acceptance_metadata_read')).length;
  await command('save_settings',{settings:{...state.settings,transform:true,copy_raw:true,copy_transformed:true,
   sounds:{started:false,stopped:false,canceled:false,transcribed:true,transformed:true,failed:true}}});
  await command('capture_action',{action:'start'});
  try {
   await browser.pause(3500);
   if((await command('progress')).capture.mic_quiet)throw Error('Warned too early');
   await $('.mic-warning').waitForDisplayed({timeout:3000});
   await expect($('.mic-warning')).toHaveText(expect.stringContaining('Check mute'));
   if(!(await command('progress')).capture.active)throw Error('Warning stopped recording');
   await browser.waitUntil(()=>sounds(state.diagnostics).includes('mic_quiet'));
   await browser.saveScreenshot('.tmp/feedback-warning.png');
   if(!title().includes('No microphone signal'))throw Error('Native recording indicator missed the warning');
   await $('.mic-warning').waitForExist({reverse:true,timeout:5000});
   const restored=(await command('progress')).capture;
   if(!restored.active||restored.mic_quiet)throw Error('Signal did not clear the warning');
   if(title().includes('No microphone signal'))throw Error('Native recording indicator did not recover');
   await command('capture_action',{action:'stop'});
  } finally {
   if((await command('progress')).capture.active)await command('capture_action',{action:'cancel'});
  }
  await browser.waitUntil(()=>sounds(state.diagnostics).includes('transcribed'));
  const first=clipboard();
  if(first!=='raw')throw Error('Raw copy failed: '+first);
  await browser.waitUntil(async()=>!(await command('progress')).operation_busy,{timeout:12000});
  await browser.waitUntil(()=>sounds(state.diagnostics).includes('failed'));
  if(sounds(state.diagnostics).join('|')!=='mic_quiet|transcribed|failed')throw Error('Unexpected cues '+sounds(state.diagnostics).join('|'));
  const second=clipboard();
  if(second!=='raw')throw Error('Lost successful raw copy: '+second);
  await expect($('.glass-orb')).toHaveAttribute('data-phase','idle');
  const before=metadataReads();
  await $('button=Copy transformed text').click();
  await $('button=Copy transformed text').waitForExist({reverse:true});
  if(clipboard()!=='cleaned')throw Error('Manual copy did not restore saved text');
  if(metadataReads()!==before)throw Error('Copy reloaded devices and credentials');
  if((await command('state')).jobs.length!==1)throw Error('Manual copy repeated processing');
 });
 it('keeps the compact warning visible with sounds off and clears it on Cancel',async()=>{
  const state=await command('state');
  if(!state.test_providers || process.env.XTALK_E2E_STOP!=='1')throw Error('Requires isolated Stop mode');
  await command('save_settings',{settings:{...state.settings,sounds:{...state.settings.sounds,failed:false}}});
  const before=sounds(state.diagnostics).length;
  await $('button[aria-label="Compact view"]').click();
  await expect($('.app')).toHaveElementClass('compact');
  await command('capture_action',{action:'start'});
  try {
   await $('.mic-warning').waitForDisplayed({timeout:6500});
   const fits=await browser.execute(()=>{
    const warning=document.querySelector('.mic-warning').getBoundingClientRect();
    const stop=document.querySelector('.glass-orb').getBoundingClientRect();
    return warning.top>=0 && warning.bottom<=stop.top && stop.bottom<=innerHeight;
   });
   await browser.pause(400);
   await browser.saveScreenshot('.tmp/feedback-compact.png');
   if(sounds(state.diagnostics).slice(before).includes('mic_quiet'))throw Error('Disabled warning sound played');
   if(!fits)throw Error('Microphone warning overlaps the compact controls');
  } finally {
   await command('capture_action',{action:'cancel'});
  }
  await $('.mic-warning').waitForExist({reverse:true});
  if((await command('progress')).capture.mic_quiet)throw Error('Cancel left a stale warning');
 });
});
