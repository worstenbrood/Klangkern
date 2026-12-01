import { useEffect, useState } from 'react';

export function useJackLayout(panel, layoutKey) {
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
      setLayout({ positions, horizontal });
    }

    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    for (const bank of element.querySelectorAll('[data-patch-bank]')) observer.observe(bank);
    return () => observer.disconnect();
  }, [panel, layoutKey]);

  return layout;
}
