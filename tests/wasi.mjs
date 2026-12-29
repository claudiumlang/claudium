// Runs a WebAssembly program: node wasi.mjs PROGRAM ARGUMENTS
import { WASI } from 'node:wasi'
import { readFile } from 'node:fs/promises'
const wasi = new WASI({ version: 'preview1', args: process.argv.slice(2), env: process.env, preopens: { '/': '/', '.': '.' } })
const program = await WebAssembly.instantiate(await WebAssembly.compile(await readFile(process.argv[2])), wasi.getImportObject())
process.exit(wasi.start(program))
