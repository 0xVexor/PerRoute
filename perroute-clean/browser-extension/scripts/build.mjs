#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const srcDir = path.join(root, 'src');
const manifestsDir = path.join(root, 'manifests');
const distDir = path.join(root, 'dist');

const chromeManifest = JSON.parse(fs.readFileSync(path.join(manifestsDir, 'chrome.mv3.json'), 'utf8'));
const version = chromeManifest.version_name || chromeManifest.version || 'beta-1.0';

const targets = [
  { name: 'chrome', manifest: 'chrome.mv3.json', archive: `egress-chrome-${version}.zip` },
  { name: 'firefox', manifest: 'firefox.mv3.json', archive: `egress-firefox-${version}.xpi` },
];

fs.mkdirSync(distDir, { recursive: true });

for (const t of targets) {
  const out = path.join(distDir, t.name);
  fs.mkdirSync(out, { recursive: true });
  fs.cpSync(srcDir, out, { recursive: true, force: true });
  fs.copyFileSync(path.join(manifestsDir, t.manifest), path.join(out, 'manifest.json'));
  console.log(`Built ${t.name} package -> ${path.relative(root, out)}`);

  const archivePath = path.join(distDir, t.archive);
  try {
    if (fs.existsSync(archivePath)) fs.unlinkSync(archivePath);
    execFileSync('zip', ['-rq', archivePath, '.'], { cwd: out, stdio: 'pipe' });
    console.log(`Packed ${t.name} release -> ${path.relative(root, archivePath)}`);
  } catch {
    /* zip utility optional on systems without zip */
  }
}
