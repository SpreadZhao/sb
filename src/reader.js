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
  }
})();
