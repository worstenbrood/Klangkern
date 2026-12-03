import { useEffect, useRef, useState } from 'react';
import { moveEffect } from './rackSlots.js';

const dragThreshold = 4;
const touchSlop = 8;
const longPressDelay = 400;
const controlsSelector = 'button, input, label, .knob, [data-editor-input]';

export const effectPositionChanged = 'effect-position-changed';

function clearDrag(drag) {
  const active = drag.current;
  if (!active) return;
  active.detachTouch?.();
  const wasDragging = active.row.hasAttribute('data-dragging');
  active.row.removeAttribute('data-dragging');
  active.row.style.removeProperty('translate');
  if (wasDragging) active.row.dispatchEvent(new Event(effectPositionChanged, { bubbles: true }));
  drag.current = null;
}

export function useEffectReorder(rack, populated, save, busy) {
  const drag = useRef(null);
  const [dropSlot, setDropSlot] = useState(null);
  const reorderable = populated.length > 1;

  useEffect(() => () => clearDrag(drag), []);
  useEffect(() => {
    clearDrag(drag);
    setDropSlot(null);
  }, [rack.revision, busy]);

  function finish() {
    clearDrag(drag);
    setDropSlot(null);
  }

  function move(from, to) {
    finish();
    if (busy) return;
    const next = moveEffect(rack, from, to, populated.map(effect => effect.index));
    if (next !== rack) save(next);
  }

  function target(group, { clientX, clientY }) {
    for (const element of document.elementsFromPoint(clientX, clientY)) {
      const row = element.closest('[data-effect-slot]');
      if (row && row !== drag.current.row && group.contains(row))
        return Number(row.dataset.effectSlot);
    }
    return null;
  }

  function translate(active, group, point) {
    active.row.setAttribute('data-dragging', '');
    active.row.style.translate = `${point.clientX - active.x}px ${point.clientY - active.y}px`;
    active.row.dispatchEvent(new Event(effectPositionChanged, { bubbles: true }));
    setDropSlot(target(group, point));
  }

  function startTouch(event, index) {
    if (busy || !reorderable || event.touches.length !== 1 || event.target.closest(controlsSelector)) return;
    finish();
    const row = event.currentTarget;
    const group = row.closest('[data-effect-reorder-group]');
    const touch = event.changedTouches[0];
    const active = {
      row, index, touchId: touch.identifier, x: touch.clientX, y: touch.clientY, held: false,
    };
    drag.current = active;
    const doc = row.ownerDocument;
    const timer = setTimeout(() => {
      active.held = true;
      translate(active, group, touch);
    }, longPressDelay);
    const matchingTouch = event => Array.from(event.changedTouches).find(point => point.identifier === active.touchId);

    function moveTouch(event) {
      const point = matchingTouch(event);
      if (!point) return;
      if (!active.held) {
        if (Math.hypot(point.clientX - active.x, point.clientY - active.y) > touchSlop) finish();
        return;
      }
      if (!event.cancelable) return finish();
      event.preventDefault();
      translate(active, group, point);
    }

    function endTouch(event) {
      const point = matchingTouch(event);
      if (!point) return;
      if (!active.held || event.type === 'touchcancel') return finish();
      if (event.cancelable) event.preventDefault();
      move(index, target(group, point));
    }

    function cancelMultipleTouches(event) {
      if (event.touches.length !== 1) finish();
    }

    doc.addEventListener('touchstart', cancelMultipleTouches, { passive: true });
    doc.addEventListener('touchmove', moveTouch, { passive: false });
    doc.addEventListener('touchend', endTouch, { passive: false });
    doc.addEventListener('touchcancel', endTouch);
    active.detachTouch = () => {
      clearTimeout(timer);
      doc.removeEventListener('touchstart', cancelMultipleTouches);
      doc.removeEventListener('touchmove', moveTouch);
      doc.removeEventListener('touchend', endTouch);
      doc.removeEventListener('touchcancel', endTouch);
    };
  }

  const groupProps = {
    'data-effect-reorder-group': '',
    onPointerMove(event) {
      const active = drag.current;
      if (active?.pointerId !== event.pointerId) return;
      if (active.revision !== rack.revision || busy) return finish();
      const x = event.clientX - active.x;
      const y = event.clientY - active.y;
      if (!active.moved && Math.hypot(x, y) < dragThreshold) return;
      active.moved = true;
      translate(active, event.currentTarget, event);
    },
    onPointerUp(event) {
      const active = drag.current;
      if (active?.pointerId !== event.pointerId) return;
      if (active.moved && active.revision === rack.revision) move(active.index, target(event.currentTarget, event));
      else finish();
    },
    onPointerCancel: cancel,
    onLostPointerCapture: cancel,
  };

  function cancel(event) {
    if (drag.current?.pointerId === event.pointerId) finish();
  }

  function controls(position) {
    const { index } = populated[position];
    const up = populated[position - 1]?.index;
    const down = populated[position + 1]?.index;
    return {
      'data-effect-slot': index,
      'data-drag-ready': !busy && reorderable,
      'data-drop-target': dropSlot === index,
      tabIndex: reorderable ? 0 : undefined,
      'aria-keyshortcuts': reorderable ? 'Alt+ArrowUp Alt+ArrowDown' : undefined,
      onTouchStart: event => startTouch(event, index),
      onContextMenu(event) {
        if (drag.current?.touchId !== undefined && drag.current.row === event.currentTarget)
          event.preventDefault();
      },
      onKeyDown(event) {
        if (event.target !== event.currentTarget || !event.altKey) return;
        if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
        event.preventDefault();
        move(index, event.key === 'ArrowUp' ? up : down);
      },
      onPointerDown(event) {
        if (busy || !reorderable || event.pointerType === 'touch' ||
            !event.isPrimary || event.button !== 0 ||
            event.target.closest(controlsSelector)) return;
        event.preventDefault();
        drag.current = {
          pointerId: event.pointerId, revision: rack.revision, index, row: event.currentTarget,
          x: event.clientX, y: event.clientY, moved: false,
        };
        event.currentTarget.setPointerCapture(event.pointerId);
      },
    };
  }

  return { groupProps, controls };
}
