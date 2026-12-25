import { expect, it } from 'vitest'
import { chooseFile, quantOf } from './gguf'
import { fixture } from './testing'

it('takes the file that the hive takes', () => {
  for (const { files, chosen } of fixture<{ files: string[]; chosen?: string }[]>('gguf_files')) {
    expect([files, chooseFile(files)]).toEqual([files, chosen ?? null])
  }
})

it.each([
  ['Q2_K/model.IQ3_XS-imat.gguf', 'IQ3_XS'],
  ['Q4_K_M/model.gguf', null],
  ['q-fp16.gguf', null],
])('the quantization of %s is %s', (path, quant) => {
  expect(quantOf(path)).toBe(quant)
})
