import React, { memo } from 'react';

export const LibraryTable = memo(function LibraryTable({ rows, online, saving, confirmRemoval }) {
  return (
    <table className="vst3-library-table" aria-label="VST3 bundles and active catalog">
      <thead>
        <tr>
          <th scope="col">Bundle</th>
          <th scope="col">Platform</th>
          <th scope="col">Active plug-ins</th>
          <th scope="col" aria-label="Actions" />
        </tr>
      </thead>
      <tbody>
        {rows.map(row => (
          <tr key={row.id}>
            <th scope="row">{row.name ?? 'Unknown bundle'}</th>
            <td>{row.windows ? 'Windows x64' : 'Linux ARM64'}</td>
            <td>{row.classes.length ? row.classes.join(', ') : online ? '—' : 'Offline'}</td>
            <td>
              {row.installed && (
                <button
                  type="button"
                  className="mixer-button preset-danger"
                  aria-label={`Remove ${row.name}`}
                  disabled={saving}
                  onClick={() => confirmRemoval(row)}
                >
                  Remove
                </button>
              )}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
});
