(() => {
  const toolbar = document.getElementById('sb-toolbar');
  const sidebars = [];
  let sidebarFrame = 0;
  function syncToolbarHeight() {
    const height = toolbar && !toolbar.hidden ? toolbar.offsetHeight : 0;
    document.body.style.setProperty('--sb-toolbar-height', height + 'px');
  }
  function fitSidebars() {
    syncToolbarHeight();
    for (const fit of sidebars) fit();
  }
  function trackSidebarTransition() {
    fitSidebars();
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    cancelAnimationFrame(sidebarFrame);
    const until = performance.now() + 240;
    const step = now => {
      fitSidebars();
      if (now < until) sidebarFrame = requestAnimationFrame(step);
    };
    sidebarFrame = requestAnimationFrame(step);
  }
  if (toolbar) {
    let lastY = Math.max(0, window.scrollY);
    let travel = 0;
    let hidden = false;
    const hideAfter = () => Math.max(toolbar.getBoundingClientRect().height, 24);
    const setHidden = next => {
      if (hidden === next) return;
      hidden = next;
      toolbar.classList.toggle('sb-toolbar-hidden', hidden);
      trackSidebarTransition();
    };
    window.addEventListener('scroll', () => {
      const y = Math.max(0, window.scrollY);
      const delta = y - lastY;
      lastY = y;
      if (!delta) return;
      if (y <= hideAfter()) {
        travel = 0;
        setHidden(false);
        return;
      }
      if ((delta > 0) !== (travel > 0)) travel = 0;
      travel += delta;
      if (travel >= 16) {
        if (!toolbar.matches(':hover') && !toolbar.querySelector(':focus-visible')) setHidden(true);
        travel = 0;
      } else if (travel <= -8) {
        setHidden(false);
        travel = 0;
      }
    }, {passive: true});
    toolbar.addEventListener('focusin', event => {
      if (event.target.matches(':focus-visible')) {
        travel = 0;
        setHidden(false);
      }
    });
  }
  const searchButton = document.getElementById('sb-search-open');
  const openSearch = () => import('/.sb/search.js').then(search => search.openSearch());
  searchButton?.addEventListener('click', openSearch);
  document.addEventListener('keydown', event => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k' && !event.altKey &&
        searchButton && !document.querySelector('dialog[open]')) {
      event.preventDefault();
      openSearch();
    }
  });
  function searchArrival() {
    if (location.hash.startsWith('#sb-find=')) import('/.sb/search.js').then(search => search.showMatch());
  }
  window.addEventListener('pageshow', searchArrival);
  window.addEventListener('hashchange', searchArrival);

  // A TODO can occur inside a sentence or on a line of its own.
  const todoStates = {todo: '○ Todo', in_progress: '◐ In progress', pending: 'Ⅱ Pending',
    done: '✓ Done', cancelled: '× Cancelled'};
  for (const todo of document.querySelectorAll('main span[data-todo]')) {
    if (todo.closest('pre, code')) continue;
    const data = todo.dataset;
    const status = data.status || 'todo';
    if (!todo.title) {
      todo.title = [['Created', data.created], ['Start', data.start], ['Scheduled', data.scheduled],
        ['Due', data.due], ['Task ID', data.taskId], ['Depends on', data.dependsOn]]
        .filter(([, value]) => value).map(([name, value]) => name + ' ' + value).join(' · ');
    }
    const label = document.createElement('span');
    label.className = 'todo-status';
    label.textContent = (todoStates[status] || status) + ' ';
    todo.prepend(label);
    if (data.priority != null) {
      const priority = document.createElement('small');
      priority.className = 'todo-priority';
      priority.textContent = 'P' + data.priority;
      todo.append(' ', priority);
    }
    for (const [value, name] of [[data.completed, 'Completed'], [data.cancelled, 'Cancelled']]) {
      if (!value) continue;
      const time = document.createElement('time');
      time.dateTime = value;
      time.textContent = name + ' ' + value;
      todo.append(' ', time);
    }
  }

  function updateListToggle(frame) {
    const [list, toggle] = frame.children;
    if (!frame.clientWidth) return;
    // Measure one line using the whole field width, including the space for the arrow.
    toggle.hidden = true;
    frame.classList.add('sb-list-measuring');
    const overflow = list.scrollWidth > list.clientWidth;
    frame.classList.remove('sb-list-measuring');
    toggle.hidden = !overflow;
    if (!overflow) toggle.open = false;
  }

  const arrays = document.querySelectorAll('.sb-properties .sb-property-array');
  const listWidths = new WeakMap();
  const listObserver = new ResizeObserver(entries => {
    for (const entry of entries) {
      const width = entry.contentRect.width;
      if (listWidths.get(entry.target) === width) continue;
      listWidths.set(entry.target, width);
      updateListToggle(entry.target);
    }
  });
  for (const frame of arrays) listObserver.observe(frame);
  document.fonts.ready.then(() => arrays.forEach(updateListToggle));

  function enableToggle(button, panel) {
    const update = () => button.setAttribute('aria-expanded', String(!panel.hidden));
    button.addEventListener('click', () => {
      panel.hidden = !panel.hidden;
      update();
    });
    update();
    button.hidden = false;
    toolbar.hidden = false;
  }

  let sidebarListeners = false;
  function fitSidebar(panel, property, toggle) {
    function fit() {
      const rect = panel.getBoundingClientRect();
      if (!rect.width) return;
      // The available viewport space is measured after any repository CSS zoom.
      const zoom = panel.currentCSSZoom || rect.width / panel.offsetWidth;
      const viewport = window.visualViewport;
      const top = viewport?.offsetTop || 0;
      const bottom = top + (viewport?.height ?? window.innerHeight);
      const height = Math.max(0, bottom - Math.max(top, rect.top)) / zoom;
      panel.style.setProperty(property, height + 'px');
    }
    sidebars.push(fit);
    if (!sidebarListeners) {
      sidebarListeners = true;
      window.addEventListener('resize', fitSidebars);
      window.addEventListener('scroll', fitSidebars, {passive: true});
      window.visualViewport?.addEventListener('resize', fitSidebars);
      window.visualViewport?.addEventListener('scroll', fitSidebars);
      if (toolbar) new ResizeObserver(fitSidebars).observe(toolbar);
    }
    toggle?.addEventListener('click', fitSidebars);
    fitSidebars();
  }

  const files = document.getElementById('sb-files');
  if (files) {
    const filesToggle = document.getElementById('sb-files-toggle');
    enableToggle(filesToggle, files);
    fitSidebar(files, '--sb-files-visible-height', filesToggle);
    async function loadBranch(target, link, paging = false) {
      if (target.hasAttribute('aria-busy')) return;
      target.setAttribute('aria-busy', 'true');
      try {
        const url = new URL(link.href);
        url.searchParams.set('view', 'tree');
        url.searchParams.set('current', location.pathname);
        const response = await fetch(url, {cache: 'no-store'});
        if (!response.ok) throw new Error('Directory unavailable');
        const template = document.createElement('template');
        template.innerHTML = await response.text();
        const branch = template.content.firstElementChild;
        if (!branch?.matches('.sb-branch')) throw new Error('Directory unavailable');
        const moveFocus = paging && target.contains(document.activeElement);
        target.replaceWith(branch);
        if (moveFocus) branch.querySelector('li summary, li a')?.focus();
      } catch {
        // Folder links also work without JavaScript or when a branch cannot load.
        if (paging) location.assign(link.href);
      } finally {
        target.removeAttribute('aria-busy');
      }
    }
    files.addEventListener('toggle', event => {
      const folder = event.target;
      if (!folder.open) return;
      const link = folder.querySelector(':scope > .sb-folder-link');
      if (link) loadBranch(link, link);
    }, true);
    files.addEventListener('click', event => {
      const link = event.target.closest('.sb-pages a');
      if (!link || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      loadBranch(link.closest('.sb-branch'), link, true);
    });
    const current = files.querySelector('[aria-current="page"]');
    if (current) {
      requestAnimationFrame(() => {
        const panel = files.getBoundingClientRect();
        if (!panel.height) return;
        const row = current.getBoundingClientRect();
        // Rectangles include CSS zoom; scrollTop uses the panel's local pixels.
        const scale = files.offsetHeight / panel.height;
        files.scrollTop += (row.top + row.height / 2 - panel.top) * scale
          - files.clientTop - files.clientHeight / 2;
      });
    }
  }

  for (const image of document.querySelectorAll('main img:not([usemap])')) {
    if (image.closest('a[href], button, label, summary, [role="button"], [role="link"]')) continue;
    image.setAttribute('role', 'button');
    image.setAttribute('aria-haspopup', 'dialog');
    if (!image.alt && !image.hasAttribute('aria-label')) image.setAttribute('aria-label', 'Preview image');
    image.tabIndex = 0;
    image.addEventListener('click', () => {
      import('/.sb/lightbox.js').then(({ openImage }) => openImage(image));
    });
    image.addEventListener('keydown', event => {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        if (!event.repeat) image.click();
      }
    });
  }

  const headingSelector = 'h1,h2,h3,h4,h5,h6';

  function blockAtAnchor(anchor, root) {
    const heading = anchor.closest(headingSelector);
    if (heading) return heading;
    const item = anchor.closest('li');
    let block = anchor.closest('p, li, th, td, pre, figcaption') || anchor;
    if (item && block.textContent.trim()) return item;
    while (block && block !== root) {
      if (!block.closest('[hidden],script,style') && (block.textContent.trim() ||
          block.matches('img, svg, video, hr, input') || block.querySelector('img, svg, video, input, hr'))) {
        return block.matches('ul, ol') ? block.querySelector('li') : block;
      }
      // Standalone anchors may be wrapped in consecutive empty paragraphs.
      while (!block.nextElementSibling && block.parentNode !== root) block = block.parentElement;
      block = block.nextElementSibling;
    }
    return null;
  }

  let highlightedBlock;
  function highlightFragment() {
    const anchor = document.querySelector('main a[id]:target, main span[data-todo][id]:target');
    const block = anchor && blockAtAnchor(anchor, anchor.closest('main'));
    highlightedBlock?.classList.remove('sb-block-highlight');
    if (block && block === highlightedBlock) void block.offsetWidth; // Restart on a repeat visit.
    highlightedBlock = block;
    if (!block) return;
    block.classList.add('sb-block-highlight');
    // For a block taller than the viewport, keep the linked line in view.
    const target = block.getBoundingClientRect().height > window.innerHeight ? anchor : block;
    target.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
  }
  // Apply the alignment after native fragment navigation and scroll restoration.
  const afterNavigation = () => requestAnimationFrame(highlightFragment);
  window.addEventListener('pageshow', afterNavigation);
  window.addEventListener('hashchange', afterNavigation);
  document.addEventListener('click', event => {
    if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.metaKey ||
        event.shiftKey || event.altKey || !location.hash) return;
    const link = event.target.closest('a[href]');
    if (link?.href === location.href && (!link.target || link.target === '_self') && !link.hasAttribute('download')) {
      // Navigating to the current fragment does not fire hashchange.
      afterNavigation();
    }
  });

  const outline = document.getElementById('sb-outline');
  if (!outline) return;

  function headingsFor(root) {
    const headings = Array.from(root.querySelectorAll(headingSelector))
      .filter(heading => heading.textContent.trim());
    let nextId = 1;
    for (const heading of headings) {
      if (heading.id) continue;
      let id;
      do { id = 'sb-heading-' + nextId++; } while (root.getRootNode().getElementById(id));
      heading.id = id;
    }
    return headings;
  }

  const main = document.querySelector('body.sb-reader > main');
  const headings = headingsFor(main);
  import('/.sb/preview.js').then(({ enablePreviews }) => enablePreviews(main, outline, headingsFor, blockAtAnchor));
  if (headings.length === 0) return;

  const topLevel = headings.reduce((level, h) => Math.min(level, Number(h.tagName[1])), 6);
  const roots = [];
  const stack = [];
  for (const heading of headings) {
    const node = {
      heading,
      label: heading.textContent.trim(),
      level: Number(heading.tagName[1]),
      children: [],
    };
    while (stack.length && stack[stack.length - 1].level >= node.level) stack.pop();
    (stack.length ? stack[stack.length - 1].children : roots).push(node);
    stack.push(node);
  }

  let nextBranchId = 1;
  function setBranch(button, sublist, expanded) {
    button.setAttribute('aria-expanded', String(expanded));
    button.title = expanded ? 'Collapse' : 'Expand';
    sublist.hidden = !expanded;
  }

  function renderOutline(nodes, target) {
    for (const node of nodes) {
      const item = document.createElement('li');
      item.style.setProperty('--sb-outline-depth', node.level - topLevel);
      const link = document.createElement('a');
      link.href = '#' + encodeURIComponent(node.heading.id);
      link.textContent = node.label;
      if (node.children.length > 0) {
        let id;
        do { id = 'sb-outline-branch-' + nextBranchId++; } while (document.getElementById(id));
        const sublist = document.createElement('ul');
        sublist.id = id;
        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'sb-outline-branch';
        button.setAttribute('aria-controls', id);
        button.setAttribute('aria-label', 'Toggle ' + node.label);
        setBranch(button, sublist, true);
        button.addEventListener('click', () => setBranch(button, sublist, sublist.hidden));
        item.append(button, link, sublist);
        target.append(item);
        renderOutline(node.children, sublist);
      } else {
        item.append(link);
        target.append(item);
      }
    }
  }

  const list = outline.querySelector('ul');
  renderOutline(roots, list);

  outline.hidden = false;
  const outlineToggle = document.getElementById('sb-outline-toggle');
  enableToggle(outlineToggle, outline);
  fitSidebar(outline, '--sb-outline-visible-height', outlineToggle);
})();
