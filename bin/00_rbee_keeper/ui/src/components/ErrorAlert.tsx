import { Alert, AlertDescription } from '@rbee/ui/atoms'
import { AlertCircle } from 'lucide-react'

/** Why something did not work, in the words of the command that failed */
export function ErrorAlert({ error }: { error: Error }) {
  return (
    <Alert variant="destructive">
      <AlertCircle className="h-4 w-4" />
      <AlertDescription className="whitespace-pre-wrap break-words overflow-wrap-anywhere">
        {error.message}
      </AlertDescription>
    </Alert>
  )
}
