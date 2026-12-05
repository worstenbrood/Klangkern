const libraryUrl = '/api/settings/vst3/library';
export const maxUploadBytes = 64 * 1024 * 1024;

async function request(path, options, fallback) {
  const response = await fetch(libraryUrl + path, options);
  if (!response.ok) {
    const result = await response.json().catch(() => null);
    throw new Error(result?.detail ?? fallback);
  }
  return response;
}

export async function installedBundles(signal) {
  return (await request('', { signal }, 'Could not read the installed VST3 bundles.')).json();
}

export async function uploadBundle(file) {
  return (await request(`?name=${encodeURIComponent(file.name)}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/octet-stream' },
    body: file,
  }, 'The Pi could not scan or install this file.')).json();
}

export async function rescanCatalog() {
  await request('/rescan', { method: 'PUT' }, 'The Pi could not start the rescan.');
}

export async function removeBundle(id) {
  await request(`?id=${encodeURIComponent(id)}`, { method: 'DELETE' }, 'The Pi could not remove this VST3 bundle.');
}
