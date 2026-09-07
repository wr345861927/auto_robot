import { readdir, readFile, mkdir, copyFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const destination = path.join(root, 'resources', 'licenses');
const inventory = [];
await mkdir(destination, { recursive: true });
async function collect(directory, group, name) {
  const files = (await readdir(directory, { withFileTypes: true })).filter(
    (item) => item.isFile() && /^(licen[cs]e|copying|notice|copyright)([._-]|$)/i.test(item.name),
  );
  for (const file of files) {
    const target = path.join(destination, group, name.replaceAll('/', '__'), file.name);
    await mkdir(path.dirname(target), { recursive: true });
    await copyFile(path.join(directory, file.name), target);
  }
  return files.map((file) => file.name);
}
async function npmPackages(directory) {
  for (const item of await readdir(directory, { withFileTypes: true })) {
    if (!item.isDirectory() || item.name.startsWith('.')) continue;
    const folder = path.join(directory, item.name);
    if (item.name.startsWith('@')) {
      await npmPackages(folder);
      continue;
    }
    let pkg;
    try {
      pkg = JSON.parse(await readFile(path.join(folder, 'package.json'), 'utf8'));
    } catch {
      continue;
    }
    inventory.push({
      group: 'npm',
      name: pkg.name,
      version: pkg.version,
      license: pkg.license,
      files: await collect(folder, 'npm', `${pkg.name}-${pkg.version}`),
    });
    try {
      await npmPackages(path.join(folder, 'node_modules'));
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
    }
  }
}
await npmPackages(path.join(root, 'node_modules'));
const cargoHome = process.env.CARGO_HOME || path.join(process.env.USERPROFILE, '.cargo');
const registry = path.join(cargoHome, 'registry', 'src');
for (const source of await readdir(registry, { withFileTypes: true })) {
  if (!source.isDirectory()) continue;
  for (const crate of await readdir(path.join(registry, source.name), { withFileTypes: true })) {
    if (!crate.isDirectory()) continue;
    inventory.push({
      group: 'cargo',
      name: crate.name,
      files: await collect(path.join(registry, source.name, crate.name), 'cargo', crate.name),
    });
  }
}
await writeFile(path.join(destination, 'inventory.json'), JSON.stringify(inventory, null, 2));
console.log(`Collected third-party notices for ${inventory.length} dependency packages.`);
