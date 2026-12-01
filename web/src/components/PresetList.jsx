import React, { useEffect, useMemo, useRef, useState } from 'react';

const pageSize = 10;
const mobileLayout = '(max-width: 640px), (pointer: coarse)';
const savedAtFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

export function PresetSummary({ preset }) {
  return (
    <>
      <strong>{preset.name}</strong>
      <time dateTime={preset.savedAt}>{savedAtFormat.format(new Date(preset.savedAt))}</time>
    </>
  );
}

export function PresetList({ presets, loading, readError, select }) {
  const [query, setQuery] = useState('');
  const [page, setPage] = useState(1);
  const [visibleCount, setVisibleCount] = useState(pageSize);
  const [mobile, setMobile] = useState(() => matchMedia(mobileLayout).matches);
  const endOfList = useRef(null);
  const term = query.trim().toLocaleLowerCase();
  const matches = useMemo(() => term
    ? presets.filter(preset => preset.name.toLocaleLowerCase().includes(term)) : presets, [presets, term]);
  const pages = Math.max(1, Math.ceil(matches.length / pageSize));
  const currentPage = Math.min(page, pages);
  const visible = mobile ? matches.slice(0, visibleCount)
    : matches.slice((currentPage - 1) * pageSize, currentPage * pageSize);
  const hasMore = mobile && visibleCount < matches.length;

  useEffect(() => {
    const media = matchMedia(mobileLayout);
    const update = () => setMobile(media.matches);
    media.addEventListener('change', update);
    update();
    return () => media.removeEventListener('change', update);
  }, []);

  useEffect(() => {
    if (!hasMore) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      observer.disconnect();
      setVisibleCount(count => count + pageSize);
    }, { rootMargin: '120px 0px' });
    observer.observe(endOfList.current);
    return () => observer.disconnect();
  }, [hasMore, visibleCount]);

  return (
    <div className="preset-browser">
      <input type="search" className="preset-search" value={query} placeholder="Search presets"
        aria-label="Search presets" onChange={event => {
          setQuery(event.target.value);
          setPage(1);
          setVisibleCount(pageSize);
        }} />
      {readError && <p className="mixer-error" role="alert">{readError}</p>}
      {loading && <p className="preset-note" role="status">Loading presets…</p>}
      {!loading && !readError && !matches.length &&
        <p className="preset-note" role="status">{term ? 'No matching presets.' : 'No saved presets.'}</p>}
      {!mobile && pages > 1 && (
        <nav className="preset-pagination" aria-label="Preset pages">
          <button type="button" className="mixer-button" disabled={currentPage === 1}
            onClick={() => setPage(currentPage - 1)}>Previous</button>
          <span aria-live="polite">Page {currentPage} of {pages}</span>
          <button type="button" className="mixer-button" disabled={currentPage === pages}
            onClick={() => setPage(currentPage + 1)}>Next</button>
        </nav>
      )}
      {visible.length > 0 && (
        <ul className="preset-list">
          {visible.map(preset => (
            <li key={preset.id}>
              <button type="button" className="mixer-button preset-result" aria-haspopup="dialog" onClick={() => select(preset)}>
                <PresetSummary preset={preset} />
              </button>
            </li>
          ))}
        </ul>
      )}
      {hasMore && <div ref={endOfList} className="preset-list-end" aria-hidden="true" />}
    </div>
  );
}
