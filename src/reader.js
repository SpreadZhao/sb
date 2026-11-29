(() => {
  const toolbar = document.getElementById('sb-toolbar');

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

  const files = document.getElementById('sb-files');
  if (files) {
    enableToggle(document.getElementById('sb-files-toggle'), files);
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

  const outline = document.getElementById('sb-outline');
  if (!outline) return;

  const headings = Array.from(
    document.querySelectorAll('body.sb-reader > main :is(h1, h2, h3, h4, h5, h6)'),
    heading => ({
      heading,
      label: heading.textContent.trim(),
      level: Number(heading.tagName[1])
    })
  ).filter(entry => entry.label);
  if (headings.length === 0) return;

  const topLevel = headings.reduce((level, entry) => Math.min(level, entry.level), 6);
  const list = outline.querySelector('ul');
  let nextId = 1;
  for (const { heading, label, level } of headings) {
    if (!heading.id) {
      let id;
      do {
        id = 'sb-heading-' + nextId++;
      } while (document.getElementById(id));
      heading.id = id;
    }
    const item = document.createElement('li');
    item.style.setProperty('--sb-outline-depth', level - topLevel);
    const link = document.createElement('a');
    link.href = '#' + encodeURIComponent(heading.id);
    link.textContent = label;
    item.append(link);
    list.append(item);
  }

  outline.hidden = false;
  enableToggle(document.getElementById('sb-outline-toggle'), outline);
})();
