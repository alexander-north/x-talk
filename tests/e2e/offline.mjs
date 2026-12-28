import {checkWindowHeart} from './check-heart.mjs';
import {nativeWindow} from './native-window.mjs';
// Hosted-CI coverage using actual native import/storage/UI, with no microphone or paid requests.
import {browser,$,expect} from '@wdio/globals';
import {mkdtempSync,writeFileSync,mkdirSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {execFileSync} from 'node:child_process';
const command=(name,args={})=>browser.execute((n,a)=>window.__TAURI_INTERNALS__.invoke(n,a),name,args);
let entry,fixture;
describe('Offline native acceptance',()=>{
 it('recovers damaged journals and loads isolated settings without a microphone',async()=>{
  const state=await command('state');
  if(state.test_providers!==true||state.capture.active)throw Error('Expected idle isolated acceptance build');
  if(state.recovery_warnings.length<1)throw Error('Damaged journals were not reported');
  await command('save_settings',{settings:{...state.settings,transcription_mode:'realtime',transcription:{provider:'elevenlabs',model:'scribe_v2',prompt:'',temperature:null},transform:true,copy_raw:false,copy_transformed:false,sounds:{started:false,stopped:false,canceled:false,transcribed:false,transformed:false,failed:false}}});
  await expect($('button[aria-label="Cancel recording"]')).not.toExist();
  const anchored=await browser.execute(()=>{
    const icon=document.querySelector('.rail-home img');
    const box=icon.parentElement;
    return getComputedStyle(box).position==='relative' && box.offsetWidth===icon.offsetWidth && box.offsetHeight===icon.offsetHeight;
  });
  if(!anchored)throw Error('Recording outline must be anchored to the icon alone');
 });
 it('imports a generated WAV through the native picker and completes both stages',async()=>{
  const dir=mkdtempSync(path.join(tmpdir(),'xtalk-fixture-'));
  const wav=Buffer.alloc(44+24000*2);
  wav.write('RIFF');wav.writeUInt32LE(wav.length-8,4);wav.write('WAVEfmt ',8);
  wav.writeUInt32LE(16,16);wav.writeUInt16LE(1,20);wav.writeUInt16LE(1,22);
  wav.writeUInt32LE(24000,24);wav.writeUInt32LE(48000,28);wav.writeUInt16LE(2,32);wav.writeUInt16LE(16,34);
  wav.write('data',36);wav.writeUInt32LE(wav.length-44,40);
  for(let i=0;i<24000;i++)wav.writeInt16LE(Math.round(4000*Math.sin(2*Math.PI*440*i/24000)),44+i*2);
  const source=fixture=path.join(dir,'synthetic.wav');writeFileSync(source,wav);
  await $('button=Import audio').click();
  execFileSync('powershell.exe',['-NoProfile','-ExecutionPolicy','Bypass','-File',fileURLToPath(new URL('../../scripts/native-dialog.ps1',import.meta.url)),'-Path',source],{timeout:90000});
  checkWindowHeart('processing');
  await browser.waitUntil(async()=>{entry=(await command('history',{offset:0}))[0];return !!entry?.transformed;},{timeout:15000});
  checkWindowHeart('done');
  if(entry.transcript!=='Acceptance raw transcript.'||entry.transformed!=='Acceptance transformed output.')throw Error('Incorrect pipeline output');
  if(entry.transcription_ms===null||entry.transformation_ms<1100)throw Error('Stage timings missing');
  const job=(await command('state')).jobs.find(j=>j.entry_id===entry.id);
  if(job.delivery!=='manual_only')throw Error('Import must not copy automatically');
  if(entry.transcript_model!=='elevenlabs / scribe_v2')throw Error('Import did not use batch mode');
  await expect($('[aria-label="Transformed output"]')).toHaveText(entry.transformed);
  mkdirSync('.tmp',{recursive:true});await browser.saveScreenshot('.tmp/offline-recorder.png');
  await browser.pause(3100);
  checkWindowHeart('idle');
 });
 it('authorizes a local MCP client, reads synthetic text and revokes access', async()=>{
  await $('button[aria-label="Settings"]').click();
  await $('button=MCP').click();
  await $('button=Other MCP client').waitForExist();
  await browser.saveScreenshot('.tmp/mcp-assistants.png');
  for(const client of ['Codex','Claude Desktop','Claude Code']){
    const connect=$('button[aria-label="Connect '+client+'"]');
    await connect.click();
    const grant=$('button=Grant access and configure');
    await grant.waitForExist();
    await expect(grant).not.toBeEnabled();
    if(!((await $('.credential-row code').getText()).includes('test-profiles')))throw Error('Profile was not isolated');
    if(client==='Codex'){
      await $('.credential-row').$('button=Cancel').click();
      await connect.click();
      await grant.waitForExist();
    }
    await $('.choices label:first-child input').click();
    await grant.click();
    await $('button=Revoke').waitForExist();
    await expect($('textarea[aria-label="Private MCP configuration"]')).not.toExist();
    await $('button=Revoke').click();
    await connect.waitForExist();
  }
  await $('button=Other MCP client').click();
  await $('input[placeholder="My local assistant"]').setValue('Offline client');
  await $('.choices label:first-child input').click();
  await browser.saveScreenshot('.tmp/mcp-settings.png');
  await $('button=Grant read access').click();
  const config=$('textarea[aria-label="Private MCP configuration"]');
  await config.waitForExist();
  const {command:exe,args,env}=JSON.parse(await config.getValue()).mcpServers['x-talk'];
  // Reproduce an older manual Codex setup in the disposable test profile.
  const root=env.XTALK_MCP_ROOT;
  if(path.dirname(root)!==path.join(tmpdir(),'x-talk','.tmp') || !/^e2e-[0-9]+$/.test(path.basename(root)))throw Error('Not an isolated root');
  await $('.credential-row select').selectByVisibleText('Codex (TOML)');
  const toml=await config.getValue();
  if(!toml.includes('[mcp_servers.x-talk]'))throw Error('Missing Codex settings');
  writeFileSync(path.join(root,'mcp','test-profiles','.codex','config.toml'),toml);
  const requests=[
    ['initialize',{protocolVersion:'2025-11-25',capabilities:{},clientInfo:{name:'test',version:'1'}}],
    ['tools/list',{}],
    ['tools/call',{name:'search_history',arguments:{phrase:'raw'}}],
    ['tools/call',{name:'read_history',arguments:{id:entry.id,revision:entry.revision,field:'original'}}],
    ['tools/call',{name:'history_stats',arguments:{phrase:'raw'}}],
    ['tools/call',{name:'search_history',arguments:{phrase:'synthetic wav'}}],
    ['tools/call',{name:'history_overview',arguments:{}}],
    ['tools/call',{name:'read_history_batch',arguments:{items:[{id:entry.id,revision:entry.revision},{id:entry.id,revision:entry.revision+1}]}}],
    ['tools/call',{name:'history_context',arguments:{id:entry.id,revision:entry.revision}}],
    ['tools/call',{name:'search_history',arguments:{topic:'raw transcript',excerpt_chars:6}}],
    ['tools/call',{name:'search_history',arguments:{filter:{from:'2026-06-04',until:'2026-06-02'}}}],
  ];
  const input=requests.map(([method,params],id)=>JSON.stringify({jsonrpc:'2.0',method,params,id})).join('\n')+'\n';
  const run=()=>execFileSync(exe,args,{env:{...process.env,...env},encoding:'utf8',timeout:30000,input})
    .trim().split('\n').map(line=>JSON.parse(line).result);
  const [,list,search,read,stats,titled,overview,batch,context,topic,invalid]=run();
  const model=Boolean(process.env.XTALK_TEST_MODEL_DIR);
  const summary=overview.structuredContent;
  if(summary?.semantic_available!==model || summary.libraries.meeting || summary.libraries.dictation.readable_records!==1 ||
     JSON.stringify(summary).includes(entry.id) || JSON.stringify(summary).includes(entry.transcript) ||
     batch.structuredContent?.items[0]?.parts[0]?.text!==entry.transcript || batch.structuredContent.items[1].status!=='stale' ||
     context.structuredContent?.records[0]?.anchor!==true || topic.structuredContent?.results[0]?.match.text.length!==6 ||
     topic.structuredContent.mode!==(model?'hybrid':'keyword_only') || !invalid.isError ||
     search.structuredContent?.coverage.eligible_records!==1 || search.structuredContent.results[0].match.reason!=='phrase')
    throw Error('Unexpected history contract');
  if(list.tools.length!==6 || search.structuredContent?.results[0]?.id!==entry.id ||
     read.structuredContent?.parts[0]?.text!==entry.transcript ||
     stats.structuredContent?.total.occurrences!==1 ||
     titled.structuredContent?.results[0]?.match.field!=='title')throw Error('MCP results did not match imported text');
  await $('button=Done').click();
  await $('button=Revoke').click();
  await $('button=Revoke').waitForExist({reverse:true});
  if(!run().slice(2).every(result=>result.isError))throw Error('Revoked MCP token still worked');
  await $('button[aria-label="Connect Codex"]').click();
  const replace=$('button=Replace entry and reconnect');
  await replace.waitForExist();
  await expect(replace).not.toBeEnabled();
  await $('.choices label:first-child input').click();
  await replace.click();
  await $('button=Revoke').waitForExist();
  if(!run().slice(2).every(result=>result.isError))throw Error('Reconnection restored the revoked token');
  await $('button=Revoke').click();
  await $('button=Revoke').waitForExist({reverse:true});
  await $('button=General').click();
  await $('button[aria-label="Recorder"]').click();
 });
 it('stages dictation retention and rejects a direct change through general settings',async()=>{
  const initial=(await command('state')).settings;
  const blocked=await browser.execute(async settings=>{
   try{await window.__TAURI_INTERNALS__.invoke('save_settings',{settings:{...settings,keep_audio:1}});return false;}
   catch(e){return /retention/i.test(e.message||String(e));}
  },initial);
  if(!blocked)throw Error('General settings bypassed the retention preview');
  await $('button[aria-label="Settings"]').click();
  const keepAll=$('//label[contains(.,"Keep all original audio")]/input');
  await keepAll.click();
  await $('button=Preview retention').click();
  await $('button=Apply retention').click();
  await browser.waitUntil(async()=>(await command('state')).settings.keep_audio===null);
  await $('button=Preview retention').waitForExist({reverse:true});
  await keepAll.click();
  const limit=$('input[aria-label="Dictation audio retention"]');
  await limit.setValue('150');
  await $('button=Preview retention').click();
  await expect($('dialog.modal')).toHaveText(expect.stringContaining('latest 150 entries'));
  await $('dialog').$('button=Cancel').click();
  await expect(limit).not.toExist();
  const state=await command('state');
  if(state.settings.keep_audio!==null || !(await command('entry',{id:entry.id})).audio)
   throw Error('Opening or canceling the proposed limit changed retention');
 });
 it('asks before closing the recording editor with unsaved text',async()=>{
  await $('button[aria-label="Transcripts"]').click();
  await $('button[title="Edit recording"]').click();
  const text=$('dialog textarea');
  await text.setValue('Unsaved words');
  for(let press=0;press<3;press++){
   await browser.keys('Escape');
   await expect($('dialog .unsaved')).toBeDisplayed();
   await expect(text).toHaveValue('Unsaved words');
  }
  await $('dialog').$('button=Keep editing').click();
  await expect($('dialog .unsaved')).not.toExist();
  await $('button[aria-label="Close dialog"]').click();
  await expect($('dialog .unsaved')).toBeDisplayed();
  await browser.saveScreenshot('.tmp/unsaved-recording.png');
  await $('dialog').$('button=Discard changes').click();
  await expect($('dialog')).not.toExist();
  if((await command('entry',{id:entry.id})).transcript!==entry.transcript)throw Error('Discarded text was saved');
  await $('button[title="Edit recording"]').click();
  await browser.keys('Escape');
  await expect($('dialog')).not.toExist();
 });
 it('names destinations, remembers each window layout and keeps small text readable',async()=>{
  await $('button[aria-label="Recorder"]').click();
  const full=nativeWindow({x:60,y:40,width:1500,height:1100});
  for(const name of ['Recorder','Transcripts','Meetings','Settings'])
   await expect($(`.nav-rail button[aria-label="${name}"] .rail-label`)).toHaveText(name);
  const restored=(saved)=>browser.waitUntil(()=>{
   const now=nativeWindow();
   return ['x','y','width','height'].every(side=>Math.abs(now[side]-saved[side])<=2);
  },{timeout:15000,timeoutMsg:`Window did not return to ${JSON.stringify(saved)}`});
  await $('button[aria-label="Compact view"]').click();
  await expect($('.app')).toHaveElementClass('compact');
  await expect($('button[aria-label="Recorder"] .rail-label')).not.toBeDisplayed();
  const small=nativeWindow({x:200,y:120,width:720,height:680});
  await $('button[aria-label="Expand workspace"]').click();
  await restored(full);
  if(await command('window_mode',{mode:'current'})!=='full')throw Error('Saved mode is not full');
  await $('button[aria-label="Compact view"]').click();
  await restored(small);
  if(await command('window_mode',{mode:'current'})!=='compact')throw Error('Saved mode is not compact');
  await $('button[aria-label="Expand workspace"]').click();
  await restored(full);
  for(const view of ['Recorder','Transcripts','Settings']){
   await $(`button[aria-label="${view}"]`).click();
   const tiny=await browser.execute(()=>[...document.querySelectorAll('.app *')].filter(el=>[...el.childNodes].some(n=>n.nodeType===3&&n.textContent.trim())&&parseFloat(getComputedStyle(el).fontSize)<11).map(el=>el.className||el.tagName));
   if(tiny.length)throw Error(`${view} has text under 11px: ${tiny.join(', ')}`);
   await browser.saveScreenshot(`.tmp/navigation-${view.toLowerCase()}.png`);
  }
 });
 it('keeps paste at cursor off until it is chosen',async()=>{
  if((await command('state')).settings.paste_at_cursor!==false)throw Error('Paste must be off by default');
  await $('button[aria-label="Settings"]').click();await $('button=Delivery and Sounds').click();
  const paste=$('//label[contains(.,"Paste automatically at cursor")]/input');
  await expect(paste).not.toBeSelected();
  await expect(paste).toBeDisabled();
  await $('//label[contains(.,"Copy transcript as soon as")]/input').click();
  await browser.waitUntil(async()=>(await command('state')).settings.copy_raw);
  await paste.click();
  await browser.waitUntil(async()=>(await command('state')).settings.paste_at_cursor===true);
  await browser.saveScreenshot('.tmp/paste-setting.png');
  await paste.click();
  await browser.waitUntil(async()=>(await command('state')).settings.paste_at_cursor===false);
 });
 it('retries a failed transcription from the recorder',async()=>{
  const settings=(await command('state')).settings;
  const save=async(prompt)=>{
   const current=(await command('state')).settings;
   await command('save_settings',{settings:{...current,transform:false,copy_raw:false,transcription:{...current.transcription,prompt}}});
  };
  await $('button[aria-label="Recorder"]').click();
  await save('acceptance failure');
  // The dropped-file path: the same native command with a file instead of the picker.
  const refused=await browser.execute(async path=>{try{await window.__TAURI_INTERNALS__.invoke('import_audio',{path});return false;}catch{return true;}},path.resolve('package.json'));
  if(!refused)throw Error('A dropped file that is not audio was accepted');
  await command('import_audio',{path:fixture});
  const notice=$('.home-job-error');
  await expect(notice).toHaveText(expect.stringContaining('Transcription failed'));
  await expect(notice).toHaveText(expect.stringContaining('charge may apply'));
  await browser.saveScreenshot('.tmp/recorder-retry.png');
  await save('');
  await notice.$('button=Retry').click();
  await browser.waitUntil(async()=>(await command('history',{offset:0}))[0].transcript==='Acceptance raw transcript.',{timeout:15000});
  await expect(notice).not.toExist();
  await browser.waitUntil(async()=>!(await command('state')).operation_busy);
  const added=(await command('history',{offset:0}))[0];
  await command('delete_entry',{id:added.id,revision:added.revision,confirmed:true});
  const current=(await command('state')).settings;
  await command('save_settings',{settings:{...current,transform:settings.transform,transcription:settings.transcription}});
 });
 it('searches both saved outputs, preserves stale transformations after editing, and confirms Clear All',async()=>{
  await $('button[aria-label="Transcripts"]').click();
  for(const search of ['raw transcript','transformed output']){
   const page=await command('recordings',{query:{search,sort:'created',descending:true,offset:0}});
   if(page.total!==1)throw Error('Search failed for '+search);
  }
  if(process.env.XTALK_TEST_MODEL_DIR){
   const search=$('input[aria-label="Search recordings"]');
   await search.setValue('transcript raw acceptance');
   await expect($('.table-text-cell + .badge')).toHaveText('Related');
   const field=(await command('recordings',{query:{search:'transcript raw acceptance',sort:'created',descending:true,offset:0}})).related[0].field;
   const picker=$('.column-picker summary');
   await picker.click();
   const shown=$(`.column-option:nth-of-type(${field==='transcript'?2:3}) input`);
   await shown.click();
   await picker.click();
   await expect($('.related-reason')).toHaveText(expect.stringContaining('Related'));
   await picker.click();
   await $('button=Reset columns').click();
   await picker.click();
   await expect($('.related-reason')).not.toExist();
   await $('button[aria-label="Clear search"]').click();
  }
  await $('button[title="Edit recording"]').click();await $('dialog textarea').setValue('Changed raw words');await $('button=Save changes').click();
  await expect($('.badge.stale')).toHaveText('Out of date');
  await $('td[data-label="Transcript"] .text-preview').click();
  await $('.original summary').click();
  await expect($('[aria-label="Original transcription"]')).toHaveText('Acceptance raw transcript.');
  await browser.saveScreenshot('.tmp/original-transcription.png');
  await $('button=Delete original').click();
  await $('button=Keep original').click();
  await $('button=Delete original').click();
  await $('button=Delete permanently').click();
  await expect($('.original')).not.toExist();
  const kept=await command('entry',{id:entry.id});
  if(kept.original_transcript!==null||kept.transcript!=='Changed raw words')throw Error('Deleting the original changed the wrong text');
  await $('button[aria-label="Close dialog"]').click();
  await $('input[aria-label="Search recordings"]').setValue('no match');
  await $('button=Clear All').click();await $('button=Cancel').click();
  if((await command('history',{offset:0})).length!==1)throw Error('Canceled confirmation deleted data');
  await $('button=Clear All').click();await $('button=Clear all recordings').click();
  if((await command('history',{offset:0})).length!==0)throw Error('Clear All was restricted by search');
 });
 it('confirms key removal, clears status, and filters unavailable providers',async()=>{
  await $('button[aria-label="Settings"]').click();await $('button=API Keys').click();
  await $('button[aria-label="Remove Anthropic key"]').click();await $('button=Cancel').click();
  if(!(await command('state')).credentials.anthropic)throw Error('Cancel removed key');
  await $('button[aria-label="Remove Anthropic key"]').click();await $('button=Remove key').click();
  await browser.waitUntil(async()=>!(await command('state')).credentials.anthropic);
  await browser.waitUntil(async()=>await browser.execute(()=>!document.querySelector('.toast')),{timeout:6000});
  await $('button=Transformation').click();await expect($('.transformation-details select option[value="anthropic"]')).not.toExist();
 });
 it('guides setup when the dictation key is missing',async()=>{
  await command('credential',{provider:'elevenlabs',action:'delete',key:null});
  await $('button[aria-label="Recorder"]').click();
  const setup=$('.setup');
  await expect(setup).toHaveText(expect.stringContaining('ElevenLabs'));
  await browser.saveScreenshot('.tmp/setup-prompt.png');
  await setup.$('button=Add API key').click();
  await $('button[aria-label="Add ElevenLabs key"]').click();
  await $('section[aria-label="ElevenLabs API key"] input').setValue('acceptance-placeholder');
  await $('section[aria-label="ElevenLabs API key"]').$('button=Save key').click();
  await browser.waitUntil(async()=>(await command('state')).credentials.elevenlabs);
  await $('button[aria-label="Recorder"]').click();
  await expect(setup).not.toExist();
  await $('button[aria-label="Settings"]').click();
 });
 it('persists the real-time setting and returns to batch when changing providers',async()=>{
  await $('button=Providers').click();
  const mode=$('select[aria-label="Recording transcription"]');
  await expect(mode).toHaveValue('realtime');
  await mode.selectByAttribute('value','batch');
  await browser.waitUntil(async()=>(await command('state')).settings.transcription_mode==='batch');
  await mode.selectByAttribute('value','realtime');
  await browser.waitUntil(async()=>(await command('state')).settings.transcription_mode==='realtime');
  await $('.two-col label:first-child select').selectByAttribute('value','openai');
  await browser.waitUntil(async()=>(await command('state')).settings.transcription_mode==='batch');
  await expect(mode.$('option[value="realtime"]')).toBeDisabled();
 });
 it('quits without hanging',async()=>{
  const pid=(await command('state')).diagnostics.pid;
  await browser.execute(()=>setTimeout(()=>window.__TAURI_INTERNALS__.invoke('quit',{discardCapture:false}),200));
  execFileSync('powershell.exe',['-NoProfile','-Command',`$p=Get-Process -Id ${pid} -ErrorAction SilentlyContinue; if($p -and !$p.WaitForExit(15000)){throw 'App did not quit'}; exit 0`],{timeout:20000});
 });
});
