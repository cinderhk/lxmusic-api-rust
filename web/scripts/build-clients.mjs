// LX custom sources must be standalone. Replace only the generated signer, never the user's config.
import { build } from 'esbuild'
import { readFile, writeFile } from 'node:fs/promises'

const { outputFiles } = await build({
  entryPoints: ['src/utils/signature.ts'],
  bundle: true,
  write: false,
  minify: true,
  target: 'es2019',
  format: 'iife',
  globalName: 'LX1',
})
const license = await readFile('node_modules/@noble/hashes/LICENSE', 'utf8')
const start = '// BEGIN LX1'
const end = '// END LX1'
const signer = [start, '/* @noble/hashes', license, '*/', outputFiles[0].text.trim(), end].join(
  '\n',
)
for (const file of ['lx-rust-source.js', 'lx-mobile-source.js']) {
  const path = '../dist/' + file
  const source = await readFile(path, 'utf8')
  const from = source.indexOf(start)
  const to = source.indexOf(end)
  if (from < 0 || to < from) throw new Error('Missing signature markers in ' + file)
  await writeFile(path, source.slice(0, from) + signer + source.slice(to + end.length))
}
