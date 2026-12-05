import React, { useEffect, useRef } from 'react';

const xButtons = [1, 2, 3];
const scrollUp = 4;
const scrollDown = 5;

export function RackEditorCanvas({ editor, values, send, settings }) {
  const { id, canvas } = editor;
  const canControl = editor.canControl !== false;
  const container = useRef(null);
  const synced = useRef(null);
  const dragging = useRef(false);
  const { wheel, pointerRate, scale } = settings;
  const interactive = settings.interactive && canControl;

  useEffect(() => {
    container.current.replaceChildren(canvas);
  }, [canvas]);

  useEffect(() => {
    if (!interactive) return;
    const moveInterval = 1000 / pointerRate;
    let held = null;
    let moveTimer = null;
    let latestMove = null;
    let lastMove = null;
    let sentAt = -Infinity;

    function clearMove() {
      clearTimeout(moveTimer);
      moveTimer = null;
      latestMove = null;
    }

    function pointer(event, button = 0, pressed = false) {
      const bounds = canvas.getBoundingClientRect();
      if (!bounds.width || !bounds.height) return;
      const x = Math.max(0, Math.min(canvas.width - 1, Math.floor((event.clientX - bounds.left) * canvas.width / bounds.width)));
      const y = Math.max(0, Math.min(canvas.height - 1, Math.floor((event.clientY - bounds.top) * canvas.height / bounds.height)));
      if (!button && lastMove?.x === x && lastMove.y === y) return;
      send(id, { type: 'pointer', x, y, button, pressed });
      lastMove = { x, y };
      sentAt = performance.now();
    }

    function down(event) {
      const button = xButtons[event.button];
      if (!event.isPrimary || !button || held) return;
      event.preventDefault();
      clearMove();
      canvas.setPointerCapture(event.pointerId);
      held = { pointerId: event.pointerId, button };
      dragging.current = true;
      pointer(event, button, true);
    }
    function move(event) {
      if (!event.isPrimary) return;
      latestMove = event;
      if (moveTimer !== null) return;
      moveTimer = setTimeout(() => {
        moveTimer = null;
        const point = latestMove;
        latestMove = null;
        if (point) pointer(point);
      }, Math.max(0, moveInterval - (performance.now() - sentAt)));
    }
    function up(event) {
      if (held?.pointerId !== event.pointerId) return;
      clearMove();
      pointer(event, held.button);
      held = null;
      dragging.current = false;
    }
    function scroll(event) {
      if (event.ctrlKey || !event.deltaY) return;
      event.preventDefault();
      clearMove();
      const button = event.deltaY < 0 ? scrollUp : scrollDown;
      pointer(event, button, true);
      pointer(event, button);
    }
    function context(event) { event.preventDefault(); }

    canvas.addEventListener('pointerdown', down);
    canvas.addEventListener('pointermove', move);
    canvas.addEventListener('pointerup', up);
    canvas.addEventListener('pointercancel', up);
    canvas.addEventListener('lostpointercapture', up);
    if (wheel) canvas.addEventListener('wheel', scroll, { passive: false });
    canvas.addEventListener('contextmenu', context);
    return () => {
      clearMove();
      dragging.current = false;
      if (held) send(id, { type: 'pointer', x: 0, y: 0, button: held.button, pressed: false });
      canvas.removeEventListener('pointerdown', down);
      canvas.removeEventListener('pointermove', move);
      canvas.removeEventListener('pointerup', up);
      canvas.removeEventListener('pointercancel', up);
      canvas.removeEventListener('lostpointercapture', up);
      canvas.removeEventListener('wheel', scroll);
      canvas.removeEventListener('contextmenu', context);
    };
  }, [canvas, id, send, interactive, wheel, pointerRate]);

  useEffect(() => {
    if (!canControl) {
      synced.current = null;
      return;
    }
    const encoded = JSON.stringify(values);
    if (synced.current?.canvas === canvas && synced.current.encoded === encoded) return;
    synced.current = { canvas, encoded };
    if (dragging.current) return;
    const changed = values.filter(([parameter, value]) => editor.parameterValues.get(parameter) !== Math.fround(value));
    if (!changed.length) return;
    send(id, { type: 'parameters', values: changed });
    for (const [parameter, value] of changed) editor.parameterValues.set(parameter, Math.fround(value));
  }, [canControl, canvas, editor, id, send, values]);

  return <>
    {!canControl && <small role="status">Read-only preview. Another viewer is controlling this editor.</small>}
    <div ref={container} data-editor-input={interactive || undefined} style={{ maxWidth: `${scale}%` }} />
  </>;
}
