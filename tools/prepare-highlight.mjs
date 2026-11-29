import { execSync } from 'node:child_process';
import { copyFile, readdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const dest = path.resolve(process.argv[2]);
for (const file of ['package.json', 'package-lock.json']) {
  await copyFile(new URL(file, import.meta.url), path.join(dest, file));
}
execSync('npm ci --ignore-scripts --no-audit --no-fund --prefer-offline', {
  cwd: dest, stdio: 'inherit',
});

const source = path.join(dest, 'node_modules/@highlightjs/cdn-assets');
const pkg = JSON.parse(await readFile(path.join(source, 'package.json'), 'utf8'));
console.log('cargo:rustc-env=SB_HIGHLIGHT_VERSION=' + pkg.version);
const { default: hljs } = await import(pathToFileURL(path.join(source, 'es/core.min.js')));

const catalog = [];
for (const file of (await readdir(path.join(source, 'es/languages'))).sort()) {
  if (!file.endsWith('.min.js')) continue;
  const name = file.slice(0, -'.min.js'.length);
  const modulePath = path.join(source, 'es/languages', file);
  const { default: grammar } = await import(pathToFileURL(modulePath));
  const definition = grammar(hljs);
  const embedded = new Set();
  const seen = new Set();
  function visit(mode) {
    if (!mode || typeof mode !== 'object' || seen.has(mode)) return;
    seen.add(mode);
    for (const id of [mode.subLanguage].flat()) {
      if (typeof id === 'string' && id !== name) embedded.add(id);
    }
    for (const child of [...(mode.contains ?? []), ...(mode.variants ?? []), mode.starts]) visit(child);
  }
  visit(definition);
  catalog.push([name, definition.aliases ?? [], [...embedded].sort()]);
}
const rows = catalog.map(entry => JSON.stringify(entry));
await writeFile(path.join(dest, 'catalog.js'),
  `// Generated from Highlight.js ${pkg.version}.\nexport default [\n${rows.join(',\n')}\n];\n`);

const arms = catalog.map(([name]) => {
  const file = name + '.min.js';
  return `    "${file}" => Some(include_str!("node_modules/@highlightjs/cdn-assets/es/languages/${file}")),\n`;
});
await writeFile(path.join(dest, 'modules.rs'),
  `match file {\n${arms.join('')}    _ => None,\n}\n`);
