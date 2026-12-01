import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

const webDirectory = fileURLToPath(new URL('.', import.meta.url));
const shortHashLength = 8;
const { version } = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8'));

function git(...args) {
  return execFileSync('git', args, { cwd: webDirectory, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
}

function buildRevision() {
  const supplied = process.env.KLANGKERN_GIT_COMMIT?.trim();
  if (supplied) {
    if (!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/i.test(supplied))
      throw new Error('KLANGKERN_GIT_COMMIT must contain a full Git commit hash.');
    return supplied.slice(0, shortHashLength).toLowerCase();
  }

  try {
    const hash = git('rev-parse', 'HEAD').slice(0, shortHashLength);
    return git('status', '--porcelain', '--untracked-files=no') ? `${hash}.dirty` : hash;
  } catch {
    return 'unknown';
  }
}

export default defineConfig({
  define: {
    __BUILD_VERSION__: JSON.stringify(`${version}+${buildRevision()}`),
  },
  server: {
    proxy: {
      '/api': { target: 'http://127.0.0.1:5080', ws: true },
    },
  },
});
