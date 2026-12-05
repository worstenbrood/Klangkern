import { useCallback, useEffect, useRef, useState } from 'react';
import { applyEditorPatch, editorWebSocketProtocol, effectEditorSocketPath } from './editorPreviewProtocol.js';

const disconnected = { phase: 'connecting', editors: [], sharedWindows: false };
const reconnectDelays = [300, 900, 2000, 4000];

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
    let attempts = 0;
    let retry;
    const url = new URL(effectEditorSocketPath, window.location.href);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.searchParams.set('fps', frameRate);
    url.searchParams.set('controls', 'true');
    const connect = () => {
      const editors = new Map();
      let sharedWindows = false;
      const publish = phase => setState({ phase, editors: [...editors.values()], sharedWindows });
      const socket = new WebSocket(url, editorWebSocketProtocol);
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
            sharedWindows = message.sharedWindows === true;
            for (const { id, title, classId } of message.editors) {
              const canvas = document.createElement('canvas');
              const context = canvas.getContext('2d', { alpha: false });
              if (!context) { socket.close(); return; }
              canvas.setAttribute('aria-label', title);
              editors.set(id, { id, classId, canvas, context, status: 'loading', parameterValues: new Map() });
            }
            publish('connected');
          } else if (editors.has(message.starting)) {
            editors.get(message.starting).status = 'starting';
            publish('connected');
          } else if (editors.has(message.closed)) {
            editors.get(message.closed).status = 'closed';
            publish('connected');
          } else if (editors.has(message.controller) && typeof message.interactive === 'boolean') {
            const editor = editors.get(message.controller);
            if (editor.canControl !== message.interactive) {
              editor.canControl = message.interactive;
              publish('connected');
            }
          } else if (editors.has(message.editor) && Number.isInteger(message.parameter)
            && Number.isFinite(message.value) && message.value >= 0 && message.value <= 1) {
            editors.get(message.editor).parameterValues.set(message.parameter, Math.fround(message.value));
            parameterHandler.current(message.editor, String(message.parameter), message.value);
          }
          return;
        }
        const editor = applyEditorPatch(editors, event.data);
        if (!editor) { socket.close(); return; }
        attempts = 0;
        if (editor.status === 'loading' || editor.status === 'starting') {
          editor.status = 'ready';
          publish('connected');
        }
      };
      socket.onclose = () => {
        if (!active) return;
        if (attempts === reconnectDelays.length) {
          publish('failed');
          return;
        }
        setState(disconnected);
        retry = setTimeout(connect, reconnectDelays[attempts++]);
      };
    };
    connect();
    return () => {
      active = false;
      clearTimeout(retry);
      connection.current?.close();
      connection.current = null;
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
    let loadingChanged = false;
    for (const id of active) {
      if (!subscribed.current.has(id)) {
        const editor = state.editors.find(candidate => candidate.id === id);
        loadingChanged ||= editor.status !== 'loading';
        editor.status = 'loading';
        editor.parameterValues.clear();
        send(id, { type: 'subscribe', active: true });
      }
    }
    subscribed.current = active;
    if (loadingChanged) setState({ ...state });
  }, [enabled, openEditors, send, state]);

  return { ...state, send };
}
