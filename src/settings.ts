import type {Settings,Transformation,Model} from './types';
export const providerNames:Record<string,string>={openai:'OpenAI',openrouter:'OpenRouter',assemblyai:'AssemblyAI',elevenlabs:'ElevenLabs',deepgram:'Deepgram',anthropic:'Anthropic'};
export function vocabularyCharge(model: Pick<Model, 'provider' | 'context_field'> | undefined, context: string) {
  if (!context.trim() || model?.context_field !== 'keyterms') return '';
  if (model.provider === 'openrouter') return 'OpenRouter charges extra for Scribe vocabulary hints. Check the current Scribe v2 keyterm rate on OpenRouter.';
  if (model.provider === 'elevenlabs') return 'ElevenLabs applies a 20% surcharge when vocabulary hints are used.';
  return '';
}
export const realtimeProviders=['elevenlabs','openrouter'];
// Mirrors OPENROUTER_REALTIME in the native domain; the first is the default.
export const openrouterRealtimeModels=[{id:'elevenlabs/scribe-v2-realtime',label:'Scribe v2 Realtime'},{id:'elevenlabs/scribe-v3-live',label:'Scribe v3 Live'}];
export const settingsSections=['General','Recording','Meetings','API Keys','Providers','Transformation','Delivery and Sounds','MCP'];
export type SettingsChange=(current:Settings)=>Settings;
export function settingsWriter(load:()=>Promise<Settings>,save:(settings:Settings)=>Promise<Settings>,updated:(settings:Settings)=>Promise<void>){
 let queue:Promise<unknown>=Promise.resolve();
 return (change:SettingsChange)=>{
  const operation=queue.then(async()=>{const current=await load();const saved=await save(change(structuredClone(current)));await updated(saved);return saved;});
  queue=operation.catch(()=>undefined);return operation;
 };
}
export function nextTheme(theme:string){return ({system:'day',day:'night',night:'system'} as Record<string,string>)[theme]??'system';}
export function textDirty(draft:Transformation,base:Transformation){return ['system','user'].some(k=>draft[k as keyof Transformation]!==base[k as keyof Transformation]);}
export function thinkingLabel(level:string){return ({none:'Off · fastest',off:'Off · fastest',minimal:'Minimal · fastest',low:'Low · fast',medium:'Medium · balanced',high:'High · slower',xhigh:'Very high · slower',max:'Maximum · slowest'} as Record<string,string>)[level]??level;}
export function thinkingValue(config:Transformation,model:Model|undefined){return config.reasoning??model?.default_reasoning??'none';}
