import { useCallback, useEffect, useRef, useState } from 'react';
import { effectEditorSocketPath } from '../editorPreviewProtocol.js';

const protocol = 'klangkern-editor-v2';
const headerBytes = 14;
const channels = 4;
const maximumWidth = 1920;
const maximumHeight = 1200;

function applyPatch(editors, update) {
  if (!(update instanceof ArrayBuffer) || update.byteLength < headerBytes) return null;
  const header = new DataView(update);
  const [id, canvasWidth, canvasHeight, left, top, width, height] =
    Array.from({ length: headerBytes / 2 }, (_, index) => header.getUint16(index * 2, true));
  const editor = editors.get(id);
  if (!editor || !width || !height || canvasWidth > maximumWidth || canvasHeight > maximumHeight
    || left + width > canvasWidth || top + height > canvasHeight
    || update.byteLength !== headerBytes + width * height * channels) return null;
  const { canvas, context } = editor;
  if (canvas.width !== canvasWidth) canvas.width = canvasWidth;
  if (canvas.height !== canvasHeight) canvas.height = canvasHeight;
  context.putImageData(new ImageData(new Uint8ClampedArray(update, headerBytes), width, height), left, top);
  return editor;
}

const disconnected = { phase: 'connecting', editors: [] };

export function useEditorPreviews(enabled, onParameter, frameRate, openEditors) {
  const [state, setState] = useState(disconnected);
  const connection = useRef(null);
  const subscribed = useRef(new Set());
  const parameterHandler = useRef(onParameter);
  useEffect(() => { parameterHandler.current = onParameter; }, [onParameter]);
  const send = useCallback((editor, command) => {
    if (connection.current?.readyState === WebSocket.OPEN) {
      connection.current.send(JSON.stringify({ editor, ...command }));
    }
  }, []);

  useEffect(() => {
    if (!enabled) return;
    let active = true;
    const editors = new Map();
    const publish = phase => setState({ phase, editors: [...editors.values()] });
    const url = new URL(effectEditorSocketPath, window.location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.searchParams.set('fps', frameRate);
    const socket = new WebSocket(url, protocol);
    connection.current = socket;
    subscribed.current = new Set();
    socket.binaryType = 'arraybuffer';

    socket.onmessage = event => {
      if (!active) return;
      if (typeof event.data === 'string') {
        let message;
        try { message = JSON.parse(event.data); }
        catch { socket.close(); return; }
        if (Array.isArray(message.editors)) {
          for (const { id, title, classId } of message.editors) {
            const canvas = document.createElement('canvas');
            const context = canvas.getContext('2d', { alpha: false });
            if (!context) { socket.close(); return; }
            canvas.setAttribute('aria-label', title);
            editors.set(id, { id, classId, canvas, context, status: 'loading', parameterValues: new Map() });
          }
          publish('connected');
        } else if (editors.has(message.closed)) {
          editors.get(message.closed).status = 'closed';
          publish('connected');
        } else if (editors.has(message.editor) && Number.isInteger(message.parameter)
          && Number.isFinite(message.value) && message.value >= 0 && message.value <= 1) {
          editors.get(message.editor).parameterValues.set(message.parameter, Math.fround(message.value));
          parameterHandler.current(message.editor, String(message.parameter), message.value);
        }
        return;
      }
      const editor = applyPatch(editors, event.data);
      if (!editor) { socket.close(); return; }
      if (editor.status === 'loading') {
        editor.status = 'ready';
        publish('connected');
      }
    };
    socket.onclose = () => { if (active) publish('failed'); };
    return () => {
      active = false;
      connection.current = null;
      socket.close();
      setState(disconnected);
    };
  }, [enabled, frameRate]);

  useEffect(() => {
    if (!enabled || state.phase !== 'connected') return;
    const active = new Set(openEditors.flatMap(({ classId, occurrence }) => {
      const editor = state.editors.filter(editor => editor.classId === classId)[occurrence];
      return editor ? [editor.id] : [];
    }));
    for (const id of subscribed.current) {
      if (!active.has(id)) send(id, { type: 'subscribe', active: false });
    }
    for (const id of active) {
      if (!subscribed.current.has(id)) send(id, { type: 'subscribe', active: true });
    }
    subscribed.current = active;
  }, [enabled, openEditors, send, state]);

  return { ...state, send };
}
