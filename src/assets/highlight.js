import catalog from './catalog.js';

const languages = new Map(catalog.map(entry => [entry[0], entry]));
for (const entry of catalog) {
  for (const alias of entry[1]) {
    if (!languages.has(alias)) languages.set(alias, entry);
  }
}

const blocks = [];
const required = new Set();
function requireGrammar(name) {
  if (required.has(name)) return;
  required.add(name);
  for (const embedded of languages.get(name)[2]) {
    if (languages.has(embedded)) requireGrammar(languages.get(embedded)[0]);
  }
}

for (const code of document.querySelectorAll('main pre > code')) {
  const label = Array.from(code.classList).find(token => token.startsWith('language-'));
  const entry = label && languages.get(label.slice('language-'.length).toLowerCase());
  if (!entry || entry[0] === 'plaintext' || code.childElementCount
      || code.matches('.nohighlight, .no-highlight')) continue;
  requireGrammar(entry[0]);
  blocks.push(code);
}

if (blocks.length) {
  const { default: hljs } = await import('./core.min.js');
  // Preserve punctuation in native aliases such as c++ and c#.
  hljs.configure({ languageDetectRe: /\blanguage-([^\s]+)/i });
  await Promise.all(Array.from(required, async name => {
    const { default: grammar } = await import('./' + name + '.min.js');
    hljs.registerLanguage(name, grammar);
  }));
  for (const code of blocks) hljs.highlightElement(code);
}
