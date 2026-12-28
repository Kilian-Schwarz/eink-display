// First import of a test that expects German sentences: loads what the page loads before the modules.
import { fileURLToPath } from 'node:url';
import { table } from './seite.mjs';

globalThis.texteDe = table([fileURLToPath(new URL('../../assets/texte/de', import.meta.url))]);
