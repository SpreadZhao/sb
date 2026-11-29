// Loaded on the first search or when following a content result.
let showDialog;
function marked(text) {
  const mark = document.createElement('mark');
  mark.textContent = text;
  return mark;
}

function pathPart(path, marks, offset) {
  const parts = document.createDocumentFragment();
  let run = '';
  let highlight = false;
  for (const c of path) {
    const next = marks.has(offset++);
    if (next !== highlight) {
      parts.append(highlight ? marked(run) : run);
      run = '';
      highlight = next;
    }
    run += c;
  }
  parts.append(highlight ? marked(run) : run);
  return parts;
}

function resultRow(hit, index) {
  const row = document.createElement('a');
  row.href = hit.url;
  row.id = 'sb-search-option-' + index;
  row.setAttribute('role', 'option');
  row.setAttribute('aria-selected', 'false');
  row.tabIndex = -1;
  const split = hit.path.lastIndexOf('/') + 1;
  const folder = hit.path.slice(0, split);
  const marks = new Set(hit.marks);
  const name = document.createElement('strong');
  name.append(pathPart(hit.path.slice(split), marks, Array.from(folder).length));
  const dir = document.createElement('small');
  dir.append(pathPart(folder, marks, 0));
  const header = document.createElement('span');
  header.className = 'sb-search-path';
  header.append(name, dir);
  row.append(header);
  if (hit.excerpt) {
    const {line, before, matched, after} = hit.excerpt;
    const excerpt = document.createElement('span');
    excerpt.className = 'sb-search-excerpt';
    const number = document.createElement('small');
    number.textContent = 'L' + line;
    excerpt.append(number, before, marked(matched), after);
    row.append(excerpt);
    row.hash = new URLSearchParams({'sb-find': matched, before, after}).toString();
  }
  return row;
}

function createSearch() {
  const css = document.createElement('link');
  css.rel = 'stylesheet';
  css.href = '/.sb/search.css';
  document.head.append(css);
  const box = document.createElement('dialog');
  box.id = 'sb-search';
  box.setAttribute('aria-label', 'Search files and content');
  box.innerHTML = `
    <div class="sb-search-bar">
      <input type="text" role="combobox" aria-label="Search files and content" placeholder="Search files and content…"
        aria-autocomplete="list" aria-controls="sb-search-results" aria-expanded="true"
        maxlength="256" spellcheck="false" autocomplete="off">
      <button type="button" class="sb-search-close" aria-label="Close search">×</button>
    </div>
    <fieldset class="sb-search-scopes" aria-label="Search scope">
      <label><input type="radio" name="sb-scope" value="all" checked>All</label>
      <label><input type="radio" name="sb-scope" value="files">File names</label>
      <label><input type="radio" name="sb-scope" value="content">Content</label>
    </fieldset>
    <div id="sb-search-results" role="listbox" aria-label="Search results"></div>
    <footer><span role="status" aria-live="polite"></span><span aria-hidden="true">↑ ↓ select · Enter open</span></footer>`;
  document.body.append(box);
  const input = box.querySelector('[role=combobox]');
  const list = box.querySelector('[role=listbox]');
  const status = box.querySelector('[role=status]');
  let selected = -1;
  let timer, request;

  function select(index) {
    if (!list.children.length) return;
    list.children[selected]?.setAttribute('aria-selected', 'false');
    selected = Math.min(Math.max(index, 0), list.children.length - 1);
    const row = list.children[selected];
    row.setAttribute('aria-selected', 'true');
    input.setAttribute('aria-activedescendant', row.id);
    row.scrollIntoView({block: 'nearest'});
  }
  function cancel() {
    clearTimeout(timer);
    request?.abort();
  }
  function update() {
    cancel();
    selected = -1;
    list.replaceChildren();
    input.removeAttribute('aria-activedescendant');
    const q = input.value.trim();
    status.textContent = q ? 'Searching…' : 'Type to search';
    if (!q) return;
    const controller = new AbortController();
    request = controller;
    const scope = box.querySelector(':checked').value;
    timer = setTimeout(async () => {
      try {
        const res = await fetch('/.sb/search?' + new URLSearchParams({q, scope}),
          {signal: controller.signal, cache: 'no-store'});
        if (!res.ok) throw new Error('search failed');
        const {total, hits} = await res.json();
        if (controller.signal.aborted) return;
        list.replaceChildren(...hits.map(resultRow));
        status.textContent = total > hits.length ? `Showing ${hits.length} of ${total} files` :
          total ? `${total} ${total === 1 ? 'file' : 'files'}` : 'No matching files';
        select(0);
      } catch {
        if (!controller.signal.aborted) status.textContent = 'Search failed';
      }
    }, 150);
  }
  input.addEventListener('input', event => { if (!event.isComposing) update(); else cancel(); });
  input.addEventListener('compositionend', update);
  box.querySelector('fieldset').addEventListener('change', () => { input.focus(); update(); });
  input.addEventListener('keydown', event => {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      select(selected + (event.key === 'ArrowDown' ? 1 : -1));
    } else if (event.key === 'Enter' && selected >= 0) {
      event.preventDefault();
      list.children[selected].click();
    }
  });
  list.addEventListener('click', event => {
    const row = event.target.closest('a');
    if (!row || event.ctrlKey || event.metaKey || event.shiftKey) return;
    box.close();
    if (row.href === location.href) requestAnimationFrame(showMatch);
  });
  box.querySelector('button').addEventListener('click', () => box.close());
  box.addEventListener('click', event => {
    if (event.target !== box) return;
    const bounds = box.getBoundingClientRect();
    if (event.clientX < bounds.left || event.clientX > bounds.right ||
        event.clientY < bounds.top || event.clientY > bounds.bottom) box.close();
  });
  box.addEventListener('close', cancel);
  return () => {
    if (!box.open) box.showModal();
    input.focus();
    input.select();
    update();
  };
}

export function openSearch() {
  showDialog ??= createSearch();
  showDialog();
}

// Match neighboring text as well, so a repeated term can land in the right paragraph.
export function showMatch() {
  const params = new URLSearchParams(location.hash.slice(1));
  const word = params.get('sb-find')?.toLowerCase();
  if (!word) return;
  const before = (params.get('before') || '').toLowerCase();
  const after = (params.get('after') || '').toLowerCase();
  const main = document.querySelector('body.sb-reader > main');
  if (!main) return;
  let best, bestScore = -1;
  const blocks = main.querySelectorAll('p,li,pre,td,th,dt,dd,h1,h2,h3,h4,h5,h6,figcaption,summary');
  for (const block of blocks) {
    const text = block.textContent.toLowerCase();
    for (let at = text.indexOf(word); at !== -1; at = text.indexOf(word, at + word.length)) {
      let left = 0, right = 0;
      while (left < before.length && text[at-left-1] === before[before.length-left-1]) left++;
      while (right < after.length && text[at+word.length+right] === after[right]) right++;
      const score = left + right;
      if (score > bestScore || (score === bestScore && best?.contains(block))) {
        bestScore = score;
        best = block;
      }
    }
  }
  if (!best) return;
  for (let details = best.closest('details'); details; details = details.parentElement.closest('details')) details.open = true;
  best.classList.remove('sb-block-highlight');
  void best.offsetWidth;
  best.classList.add('sb-block-highlight');
  best.scrollIntoView({block: 'center', behavior: 'instant'});
}
