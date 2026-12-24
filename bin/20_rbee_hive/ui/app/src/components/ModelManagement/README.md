# Model Management

Lists the models downloaded to this machine and deletes them. Data and operations come from
`@rbee/rbee-hive-react`.

- `index.tsx` - loads the models, holds the selected one, handles delete
- `DownloadedModelsView.tsx` - table with loading, error and empty states
- `ModelDetailsPanel.tsx` - details of the selected model, with the delete button
- `types.ts` - `ModelInfo`, from the SDK
