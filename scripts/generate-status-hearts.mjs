// Run from the repository root after changing heart.svg or the Windows status marks.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';

const heart = readFileSync('src/assets/heart.svg', 'utf8');
const output = '.tmp/status-hearts';
mkdirSync(output, { recursive: true });
function render(name, mark) {
  const svg = output + '/' + name + '.svg';
  writeFileSync(svg, heart.replace('</svg>', mark + '</svg>'));
  execFileSync(process.execPath, ['node_modules/@tauri-apps/cli/tauri.js', 'icon', svg, '-o', output, '--png', '128']);
  copyFileSync(output + '/128x128.png', 'src-tauri/icons/' + name + '.png');
}

for (let frame = 0; frame < 4; frame++) {
  render('processing-' + frame, `
    <circle cx="64" cy="60" r="30" fill="#11245a" stroke="white" stroke-width="4"/>
    <path d="M64 36a24 24 0 0 0 0 48Z" fill="#69edff" transform="rotate(${frame * 90} 64 60)"/>`);
}
render('done', `
  <circle cx="64" cy="60" r="30" fill="#007947" stroke="white" stroke-width="4"/>
  <path d="M47 60l11 11 23-24" stroke="white" stroke-width="10" fill="none" stroke-linecap="round" stroke-linejoin="round"/>`);
