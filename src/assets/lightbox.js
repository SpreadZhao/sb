// Loaded on demand when the user opens a standalone note image.
let showImage;

function createImagePreview() {
  const dialog = document.createElement('dialog');
  dialog.id = 'sb-image-preview';
  dialog.setAttribute('aria-label', 'Image preview');
  dialog.innerHTML = `
    <button type="button" class="sb-preview-close" aria-label="Close preview" autofocus>×</button>
    <div class="sb-preview-view">
      <button type="button" class="sb-preview-zoom" aria-label="Zoom image" aria-pressed="false" title="Scroll to zoom, drag to pan">
        <img alt="" draggable="false">
      </button>
    </div>`;
  const close = dialog.querySelector('.sb-preview-close');
  const view = dialog.querySelector('.sb-preview-view');
  const zoom = dialog.querySelector('.sb-preview-zoom');
  const image = zoom.querySelector('img');
  close.addEventListener('click', () => dialog.close());
  dialog.addEventListener('click', event => {
    if (event.target === view || event.target === dialog) dialog.close();
  });
  function setImageWidth(width) {
    image.style.width = width;
    zoom.setAttribute('aria-pressed', String(width !== ''));
  }
  function canPan() {
    return view.scrollWidth > view.clientWidth || view.scrollHeight > view.clientHeight;
  }
  const sizeObserver = new ResizeObserver(() => zoom.classList.toggle('can-pan', canPan()));
  sizeObserver.observe(view);
  sizeObserver.observe(zoom);

  let drag;
  let didDrag = false;
  zoom.addEventListener('pointerdown', event => {
    didDrag = false;
    if (event.pointerType !== 'mouse' || event.button !== 0 || !canPan()) return;
    drag = { id: event.pointerId, x: event.clientX, y: event.clientY,
      left: view.scrollLeft, top: view.scrollTop, scale: view.currentCSSZoom || 1 };
    zoom.setPointerCapture(event.pointerId);
  });
  zoom.addEventListener('pointermove', event => {
    if (event.pointerId !== drag?.id) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    if (!didDrag && Math.hypot(dx, dy) < 4) return;
    didDrag = true;
    view.scrollTo(drag.left - dx / drag.scale, drag.top - dy / drag.scale);
  });
  zoom.addEventListener('lostpointercapture', event => {
    if (event.pointerId === drag?.id) drag = undefined;
  });
  dialog.addEventListener('close', () => {
    if (drag && zoom.hasPointerCapture(drag.id)) zoom.releasePointerCapture(drag.id);
    drag = undefined;
  });
  zoom.addEventListener('click', event => {
    if (didDrag && event.detail > 0) return;
    setImageWidth(image.style.width ? '' : 'auto');
  });
  zoom.addEventListener('wheel', event => {
    if (!event.deltaY || !image.naturalWidth || !image.naturalHeight) return;
    event.preventDefault();
    const before = image.getBoundingClientRect();
    const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16
      : event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? view.clientHeight : 1;
    const factor = Math.exp(-event.deltaY * unit * 0.002);
    const cssZoom = image.currentCSSZoom || 1;
    const minWidth = Math.min(image.naturalWidth / 10, view.clientWidth,
      view.clientHeight * image.naturalWidth / image.naturalHeight);
    const width = Math.max(minWidth, Math.min(image.naturalWidth * 8, before.width * factor / cssZoom));
    setImageWidth(width + 'px');

    // Keep the point under the cursor stationary where the scroll range allows it.
    const after = image.getBoundingClientRect();
    const x = (event.clientX - before.left) / before.width;
    const y = (event.clientY - before.top) / before.height;
    view.scrollBy((after.left + x * after.width - event.clientX) / cssZoom,
      (after.top + y * after.height - event.clientY) / cssZoom);
  }, { passive: false });
  document.body.append(dialog);
  return source => {
    // The note's CSS zoom should not scale the original-size preview.
    dialog.style.zoom = 1 / (document.body.currentCSSZoom || 1);
    image.src = source.currentSrc || source.src;
    image.alt = source.alt;
    setImageWidth('');
    source.focus({ preventScroll: true });
    dialog.showModal();
    view.scrollTo(0, 0);
  };
}

export function openImage(source) {
  showImage ??= createImagePreview();
  showImage(source);
}
