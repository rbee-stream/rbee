// The commands that pages give for a model. Its name comes from any repository of HuggingFace, and people and agents
// paste them into a shell.

/** An argument for a shell: in quotes when it has characters that a shell reads as its own */
export const shellWord = (word: string) => (/^[\w./:-]+$/.test(word) ? word : `'${word.replaceAll("'", `'\\''`)}'`)

/** Download a model to a machine and start it. `model` is a shellWord, or a placeholder. */
export const modelCommands = (model: string) => [
  `rbee model --hive <hive> download ${model}`,
  `rbee worker --hive <hive> spawn --model ${model}`,
]
