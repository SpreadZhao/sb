// Keep a note in an inert template until a particular target is selected.
const cache = new Map();
async function noteBody(url, headingsFor) {
  const key = url.pathname;
  const previous = cache.get(key);
  if (previous && Date.now() < previous.until) return previous.body;
  const body = (async () => {
    const response = await fetch('/.sb/preview?' + new URLSearchParams({path: key}));
    if (!response.ok) throw new Error('Preview unavailable');
    const template = document.createElement('template');
    template.innerHTML = await response.json();
    headingsFor(template.content);
    return template.content;
  })();
  cache.delete(key);
  cache.set(key, {body, until: Date.now() + 30_000});
  if (cache.size > 8) cache.delete(cache.keys().next().value);
  try { return await body; }
  catch (error) {
    if (cache.get(key)?.body === body) cache.delete(key);
    throw error;
  }
}

const headings = 'h1,h2,h3,h4,h5,h6';
function excerpt(root, id, base, blockAtAnchor) {
  if (!id) {
    const fragment = document.createDocumentFragment();
    let blocks = 0;
    for (const node of root.children) {
      if (node.matches('.sb-properties,script,style,template,[hidden]') ||
          (!node.textContent.trim() && !node.matches('img') && !node.querySelector('img'))) continue;
      fragment.append(readingCopy(node, base));
      if (!node.matches(headings) && ++blocks === 3) break;
    }
    return fragment;
  }
  const anchor = root.querySelector('#' + CSS.escape(id));
  if (!anchor) return null;
  // A query may have generated additional numbered headings in the live note.
  if (/^sb-heading-\d+$/.test(id) && Array.from(root.querySelectorAll('[data-sb-preview-query]'))
      .some(query => query.compareDocumentPosition(anchor) & Node.DOCUMENT_POSITION_FOLLOWING)) return null;
  const block = blockAtAnchor(anchor, root);
  if (!block) return null;
  if (!block.matches(headings)) {
    const container = block.matches('li') ? block.parentElement?.localName :
      block.matches('td,th,tr') ? 'table' : null;
    if (!container) return readingCopy(block, base);
    const wrapper = document.createElement(container);
    const row = block.matches('td,th') ? wrapper.insertRow() : wrapper;
    row.append(readingCopy(block, base));
    return wrapper;
  }
  const range = root.ownerDocument.createRange();
  range.selectNodeContents(root);
  range.setStartBefore(block);
  for (const next of root.querySelectorAll(headings)) {
    if ((block.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING) &&
        Number(next.tagName[1]) <= Number(block.tagName[1])) {
      range.setEndBefore(next);
      break;
    }
  }
  return readingCopy(root, base, range);
}

const htmlTags = new Set(('a abbr b bdi bdo blockquote br caption cite code dd del details div dl dt em ' +
  'figcaption figure h1 h2 h3 h4 h5 h6 hr i img input kbd li mark ol p pre q s samp small span strong ' +
  'sub summary sup table tbody td tfoot th thead tr u ul var wbr').split(' '));
const mathNamespace = 'http://www.w3.org/1998/Math/MathML';
const mathTags = new Set(('math mrow mi mn mo mtext mspace ms mfrac msqrt mroot mstyle merror mpadded ' +
  'mphantom mfenced menclose msub msup msubsup munder mover munderover mmultiscripts mprescripts none ' +
  'mtable mtr mtd semantics').split(' '));

// Only insert reading content. URLs in a clone belong to the destination note;
// IDs, event handlers, styles and active embeds belong to the original page.
function readingCopy(source, base, range) {
  if (source.nodeType === Node.TEXT_NODE) return document.createTextNode(source.data);
  const result = document.createDocumentFragment();
  let el = result;
  if (source.nodeType === Node.ELEMENT_NODE) {
    if (source.matches('script,style,template,iframe,object,embed,form,link,base,annotation,annotation-xml,[hidden],.sb-properties')) return result;
    if (source.localName === 'svg') {
      const img = document.createElement('img');
      img.alt = source.querySelector('title')?.textContent || '';
      img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(new XMLSerializer().serializeToString(source));
      result.append(img);
      return result;
    }
    const tag = source.localName;
    if (source.namespaceURI === mathNamespace && mathTags.has(tag)) el = document.createElementNS(mathNamespace, tag);
    else if (source.namespaceURI === 'http://www.w3.org/1999/xhtml' && htmlTags.has(tag)) el = document.createElement(tag);
    if (el !== result) {
      for (const attr of ['alt','title','colspan','rowspan','start','display','mathvariant','stretchy','displaystyle']) {
        if (source.hasAttribute(attr)) el.setAttribute(attr, source.getAttribute(attr));
      }
      if (tag === 'a' || tag === 'img') {
        const attr = tag === 'a' ? 'href' : 'src';
        const raw = source.getAttribute(attr);
        if (raw) {
          try {
            const url = new URL(raw, base);
            if (['https:', 'http:'].includes(url.protocol) || (tag === 'a' && url.protocol === 'mailto:') ||
                (tag === 'img' && /^data:image\//i.test(raw))) el.setAttribute(attr, url.href);
          } catch { /* Keep the label for an invalid URL. */ }
        }
      }
      if (tag === 'input') {
        if (source.type !== 'checkbox') return result;
        el.type = 'checkbox';
        el.checked = source.checked;
        el.disabled = true;
      }
      result.append(el);
    }
  }
  for (const child of source.childNodes) {
    if (!range || range.intersectsNode(child)) el.append(readingCopy(child, base, range));
  }
  return result;
}

export function enablePreviews(main, outline, headingsFor, blockAtAnchor) {
  if (typeof HTMLElement.prototype.showPopover !== 'function') return;
  const card = document.createElement('aside');
  card.id = 'sb-link-preview';
  card.setAttribute('popover', 'manual');
  card.setAttribute('aria-label', 'Note preview');
  card.innerHTML = '<header><a></a></header><article tabindex="0" aria-label="Preview content"></article>';
  const openNote = card.querySelector('header a');
  const content = card.querySelector('article');
  document.body.append(card);
  let active = null, openTimer, closeTimer;

  function isOpen() { return card.matches(':popover-open'); }
  function close() {
    clearTimeout(openTimer);
    clearTimeout(closeTimer);
    active?.removeAttribute('aria-details');
    active = null;
    if (isOpen()) card.hidePopover();
  }
  function position() {
    if (!active || !isOpen()) return;
    const rect = active.getBoundingClientRect();
    const width = document.documentElement.clientWidth;
    const height = window.innerHeight;
    if (rect.bottom <= 0 || rect.top >= height || rect.right <= 0 || rect.left >= width) { close(); return; }
    const gap = 12, edge = 6;
    const cardWidth = card.getBoundingClientRect().width;
    const scale = card.currentCSSZoom || cardWidth / card.offsetWidth || 1;
    const right = rect.right + gap + cardWidth <= width - edge;
    const beside = right || rect.left - gap - cardWidth >= edge;
    const above = rect.top > height - rect.bottom;
    const space = beside ? height - 2 * edge :
      (above ? rect.top : height - rect.bottom) - gap - edge;
    if (space <= 0) { close(); return; }
    card.style.maxHeight = 'min(24rem, ' + space / scale + 'px)';
    const size = card.getBoundingClientRect();
    const left = beside ? (right ? rect.right + gap : rect.left - size.width - gap) :
      Math.max(edge, Math.min(rect.left, width - size.width - edge));
    const top = beside ? Math.max(edge, Math.min(rect.top, height - size.height - edge)) :
      above ? rect.top - size.height - gap : rect.bottom + gap;

    // Move by the measured delta so theme offsets don't displace the preview.
    const x = parseFloat(card.style.left) || 0;
    const y = parseFloat(card.style.top) || 0;
    card.style.left = x + (left - size.left) / scale + 'px';
    card.style.top = y + (top - size.top) / scale + 'px';
    const placed = card.getBoundingClientRect();
    const clearance = Math.max(placed.left - rect.right, rect.left - placed.right,
      placed.top - rect.bottom, rect.top - placed.bottom);
    // Allow subpixel rounding, but never leave a misplaced card over the link.
    if (clearance < gap - 0.5 || placed.left < 0 || placed.right > width ||
        placed.top < 0 || placed.bottom > height) close();
  }
  new ResizeObserver(position).observe(card);
  window.addEventListener('resize', position);
  document.addEventListener('scroll', event => {
    if (!card.contains(event.target)) position();
  }, true);

  async function show(link, url) {
    const current = () => active === link;
    let fragment;
    try {
      const root = url.pathname === location.pathname ? main : await noteBody(url, headingsFor);
      if (!current()) return;
      fragment = excerpt(root, decodeURIComponent(url.hash.slice(1)), url, blockAtAnchor);
    } catch { /* The original link remains available. */ }
    if (!current()) return;
    const name = url.pathname.split('/').pop();
    try { openNote.textContent = decodeURIComponent(name); } catch { openNote.textContent = name; }
    openNote.href = url.href;
    content.replaceChildren(fragment?.hasChildNodes() ? fragment : 'Open note to view this target.');
    content.scrollTop = 0;
    link.setAttribute('aria-details', card.id);
    card.showPopover();
    position();
  }
  function enter(event) {
    if (event.pointerType === 'touch') return;
    const link = event.target.closest('a[href]');
    if (!link || link.contains(event.relatedTarget) || link.hasAttribute('download') ||
        (event.type === 'focusin' && !link.matches(':focus-visible'))) return;
    let url;
    try { url = new URL(link.href, location.href); } catch { return; }
    if (url.origin !== location.origin || !/\.md$/i.test(url.pathname) || url.hash.startsWith('#sb-find=')) return;
    clearTimeout(closeTimer);
    if (active === link) return;
    close();
    active = link;
    openTimer = setTimeout(() => show(link, url), 300);
  }
  function leave(event) {
    if (!active || active.contains(event.relatedTarget) || card.contains(event.relatedTarget)) return;
    if (!isOpen()) { close(); return; }
    clearTimeout(closeTimer);
    closeTimer = setTimeout(() => {
      if (!active?.matches(':hover,:focus-visible') && !card.matches(':hover,:focus-within')) close();
    }, 180);
  }
  for (const area of [main, outline]) {
    area.addEventListener('pointerover', enter);
    area.addEventListener('focusin', enter);
    for (const type of ['pointerout', 'focusout']) area.addEventListener(type, event => {
      if (active?.contains(event.target)) leave(event);
    });
  }
  for (const type of ['pointerenter', 'focusin']) card.addEventListener(type, () => clearTimeout(closeTimer));
  for (const type of ['pointerleave', 'focusout']) card.addEventListener(type, leave);
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && active) {
      if (card.contains(document.activeElement)) active.focus({preventScroll: true});
      close();
    } else if (event.key === 'ArrowDown' && active === event.target && isOpen()) {
      event.preventDefault();
      content.focus({preventScroll: true});
    }
  });
  document.addEventListener('click', event => {
    if (!card.contains(event.target) || event.target.closest('a[href]')) close();
  });
  window.addEventListener('pagehide', close);
}
