export const effectEditorSocketPath = '/api/effects/editor/ws';

export const editorWebSocketProtocol = 'klangkern-editor-v2';
const headerBytes = 14;
const channels = 4;
const maximumWidth = 1920;
const maximumHeight = 1200;

export function applyEditorPatch(editors, update) {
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
