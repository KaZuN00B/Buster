'use client';
import { useEffect, useRef } from 'react';

export type MenuItem = 'sep' | { label: string; onClick: () => void; disabled?: boolean; hint?: string };

/** A small pop-up menu at a screen position (right-click menu, Export menu). Closes on Esc, on a click elsewhere and when the window loses focus. */
export function PopMenu({ x, y, items, onClose }: { x: number; y: number; items: MenuItem[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const down = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && close.current();
    const key = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), close.current());
    const blur = () => close.current();
    document.addEventListener('mousedown', down, true);
    window.addEventListener('keydown', key, true);
    window.addEventListener('blur', blur);
    return () => {
      document.removeEventListener('mousedown', down, true);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('blur', blur);
    };
  }, []);
  const style = { left: Math.max(4, Math.min(x, window.innerWidth - 250)), top: Math.max(4, Math.min(y, window.innerHeight - items.length * 32 - 12)) };
  return (
    <div className="ctxmenu" ref={ref} style={style} role="menu">
      {items.map((it, i) =>
        it === 'sep' ? (
          <div key={i} className="csep" />
        ) : (
          <button key={i} role="menuitem" disabled={it.disabled} onClick={() => (it.onClick(), close.current())}>
            {it.label}
            {it.hint && <kbd>{it.hint}</kbd>}
          </button>
        ),
      )}
    </div>
  );
}
