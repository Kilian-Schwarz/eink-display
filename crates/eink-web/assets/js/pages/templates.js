// Foto eines neuen Elements: { album } für Wechsel oder { name } für ein festes Foto; first ist das Rückfallbild.
export function photoProps({ album, name, first, everyMinutes = 180, order = 'shuffle' }) {
  if (album) return { source: { kind: 'album', album, everyMinutes, order }, image: first || '' };
  return { source: undefined, image: name || '' };
}
