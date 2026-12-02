import { useEffect, useState } from 'react';

export function useJackLayout(panel, layoutKey, positionEvent) {
  const [layout, setLayout] = useState({ positions: {}, horizontal: false });

  useEffect(() => {
    const element = panel.current;
    if (!element) return;

    function measure() {
      const bounds = element.getBoundingClientRect();
      const positions = Object.fromEntries(Array.from(element.querySelectorAll('[data-patch-point]'), jack => {
        const rect = jack.getBoundingClientRect();
        return [jack.dataset.patchPoint, [rect.left - bounds.left + rect.width / 2, rect.top - bounds.top + rect.height / 2]];
      }));
      const horizontal = getComputedStyle(element).getPropertyValue('--patch-cable-direction').trim() === 'horizontal';
      setLayout(previous => {
        const keys = Object.keys(positions);
        if (previous.horizontal === horizontal && keys.length === Object.keys(previous.positions).length
          && keys.every(key => previous.positions[key]?.[0] === positions[key][0]
            && previous.positions[key]?.[1] === positions[key][1])) return previous;
        return { positions, horizontal };
      });
    }

    measure();
    let frame = null;
    function scheduleMeasure() {
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        measure();
      });
    }

    if (positionEvent) element.addEventListener(positionEvent, scheduleMeasure);
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    for (const bank of element.querySelectorAll('[data-patch-bank]')) observer.observe(bank);
    return () => {
      observer.disconnect();
      if (positionEvent) element.removeEventListener(positionEvent, scheduleMeasure);
      if (frame !== null) cancelAnimationFrame(frame);
    };
  }, [panel, layoutKey, positionEvent]);

  return layout;
}
