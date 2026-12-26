// Ordner für Seiten: die Regeln ohne Oberfläche (auch für node:test).

/** Die Seite, die man immer finden muss: auf dem Rahmen oder Standard. */
export const keepVisible = (design, shownId) => design.active || design.id === shownId;

/** Ordner, in dem die Seite wirklich liegt, sonst null. */
export const folderOf = (design, folders) => folders.find((f) => f.id === design.folder) || null;

/**
 * Was die Seitenübersicht zeigt. folderId = geöffneter Ordner, sonst oben:
 * dort die Seiten ohne Ordner und dazu die gezeigte und die Standardseite.
 * Liefert { folder, missing, tiles: [{ id, name, pages }], pages }.
 */
export function overview(designs, folders, { folderId = null, shownId = null } = {}) {
  if (folderId) {
    const folder = folders.find((f) => f.id === folderId) || null;
    return { folder, missing: !folder, tiles: [], pages: folder ? designs.filter((d) => d.folder === folder.id) : [] };
  }
  return {
    folder: null,
    missing: false,
    tiles: folders.map((f) => ({ id: f.id, name: f.name, pages: designs.filter((d) => d.folder === f.id) })),
    pages: designs.filter((d) => !folderOf(d, folders) || keepVisible(d, shownId)),
  };
}

/** Für Auswahllisten: oben lose, gezeigte und Standardseite, darunter je Ordner eine Gruppe (ohne leere). */
export function pickGroups(designs, folders, shownId = null) {
  const { tiles, pages } = overview(designs, folders, { shownId });
  return { top: pages, groups: tiles.filter((t) => t.pages.length) };
}

/** Vor dem Verschieben merken, wohin „Rückgängig“ jede Seite zurücklegt. */
export function undoMoves(designs, folders, ids) {
  const back = new Map();
  for (const design of designs.filter((d) => ids.includes(d.id))) {
    const folder = folderOf(design, folders)?.id || null;
    back.set(folder, [...(back.get(folder) || []), design.id]);
  }
  return [...back].map(([folder, pages]) => ({ folder, pages }));
}
