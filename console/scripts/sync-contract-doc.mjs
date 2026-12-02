import { readFileSync, writeFileSync } from 'node:fs';

const contractPath = new URL('../src/api/contract.ts', import.meta.url);
const docPath = new URL('../../docs/design/ADMIN-API.md', import.meta.url);
const begin = '<!-- contract:begin -->';
const end = '<!-- contract:end -->';

const contract = readFileSync(contractPath, 'utf8').trimEnd();
const doc = readFileSync(docPath, 'utf8');
const start = doc.indexOf(begin);
const stop = doc.indexOf(end);
if (start === -1 || stop === -1 || stop < start) {
  throw new Error('contract markers are missing in ADMIN-API.md');
}
const block = `${begin}\n\n\`\`\`ts\n${contract}\n\`\`\`\n\n${end}`;
writeFileSync(docPath, doc.slice(0, start) + block + doc.slice(stop + end.length));
