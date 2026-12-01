import React, { useRef, useState } from 'react';
import { RackIconButton } from './RackIconButton.jsx';
import { moveEffect } from './rackSlots.js';

export function useEffectReorder(rack, populated, save, busy) {
  const drag = useRef(null);
  const [dropSlot, setDropSlot] = useState(null);
  const reorderable = populated.length > 1;

  function finish() {
    drag.current = null;
    setDropSlot(null);
  }

  function move(from, to) {
    finish();
    if (busy) return;
    const next = moveEffect(rack, from, to);
    if (next !== rack) save(next);
  }

  function target(event) {
    const row = document.elementFromPoint(event.clientX, event.clientY)?.closest('[data-effect-slot]');
    return row && event.currentTarget.contains(row) ? Number(row.dataset.effectSlot) : null;
  }

  const groupProps = {
    onPointerMove(event) {
      const active = drag.current;
      if (active?.pointerId !== event.pointerId) return;
      const slot = target(event);
      setDropSlot(slot === active.index ? null : slot);
    },
    onPointerUp(event) {
      const active = drag.current;
      if (active?.pointerId !== event.pointerId) return;
      if (active.revision === rack.revision) move(active.index, target(event));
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
      rowProps: {
        'data-effect-slot': index,
        'data-reorderable': reorderable,
        'data-drag-ready': !busy && reorderable,
        'data-drop-target': dropSlot === index,
        tabIndex: reorderable ? 0 : undefined,
        'aria-keyshortcuts': reorderable ? 'Alt+ArrowUp Alt+ArrowDown' : undefined,
        onKeyDown(event) {
          if (event.target !== event.currentTarget || !event.altKey) return;
          if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
          event.preventDefault();
          move(index, event.key === 'ArrowUp' ? up : down);
        },
        onPointerDown(event) {
          if (busy || !reorderable || event.pointerType === 'touch' ||
              !event.isPrimary || event.button !== 0 ||
              event.target.closest('button, input, label, .knob')) return;
          event.preventDefault();
          drag.current = { pointerId: event.pointerId, revision: rack.revision, index };
          event.currentTarget.setPointerCapture(event.pointerId);
        },
      },
      buttons: reorderable && <div className="rack-reorder-buttons">
        <RackIconButton label={`Move effect ${index + 1} up`} path="m6 15 6-6 6 6"
          disabled={busy || up == null} onClick={() => move(index, up)} />
        <RackIconButton label={`Move effect ${index + 1} down`} path="m6 9 6 6 6-6"
          disabled={busy || down == null} onClick={() => move(index, down)} />
      </div>,
    };
  }

  return { groupProps, controls };
}
