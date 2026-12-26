// Derselbe Ausschnitt wie beim Füllen eines Felds: so groß wie möglich, um die wichtige Stelle
// gelegt und am Bildrand angehalten.
export function cropRect(width, height, aspect, focus) {
  const w = width / height > aspect ? height * aspect : width;
  const h = width / height > aspect ? height : width / aspect;
  const clamp = (v, max) => Math.min(max, Math.max(0, v));
  return { x: clamp((focus?.x ?? 0.5) * width - w / 2, width - w), y: clamp((focus?.y ?? 0.5) * height - h / 2, height - h), w, h };
}
