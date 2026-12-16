import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

export function checkWindowHeart(phase) {
 execFileSync('powershell.exe',['-NoProfile','-ExecutionPolicy','Bypass','-File',
  fileURLToPath(new URL('./check-heart.ps1',import.meta.url)),'-ProcessId',process.env.XTALK_DIALOG_PID,
  '-Phase',phase],{timeout:10000});
}
