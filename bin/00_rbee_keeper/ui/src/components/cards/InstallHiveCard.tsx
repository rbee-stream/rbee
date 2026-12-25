// Puts a hive on another machine. Suggests the names in the ssh configuration; none is contacted until one is chosen.

import {
  Button,
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  DropdownMenuItem,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  SplitButton,
} from '@rbee/ui/atoms'
import { Download, FileEdit, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { commands } from '@/generated/bindings'
import { useCommandStore } from '../../store/commandStore'
import { useHiveActions, useMachines, useSshHosts } from '../../store/hiveQueries'

export function InstallHiveCard() {
  const { data: machines = [] } = useMachines()
  const { data: hosts = [], error, refetch } = useSshHosts()
  const { installAndStart } = useHiveActions()
  const { isExecuting } = useCommandStore()
  const [chosen, setChosen] = useState('')

  const available = hosts.filter((host) => !machines.some((machine) => machine.name === host))
  // After the install it is on the list, and no longer here.
  const host = available.includes(chosen) ? chosen : ''

  const openSshConfig = async () => {
    const result = await commands.sshOpenConfig()
    if (result.status === 'error') console.error('Failed to open SSH config:', result.error)
  }

  return (
    <Card className="w-80 h-80 max-w-sm flex flex-col">
      <CardHeader>
        <CardTitle>Install Hive</CardTitle>
        <CardDescription>Install and start a hive on another machine, over ssh</CardDescription>
        <CardAction>
          <Button variant="ghost" size="icon" onClick={() => refetch()} className="h-8 w-8" aria-label="Refresh">
            <RefreshCw className="h-4 w-4" />
          </Button>
        </CardAction>
      </CardHeader>
      <div className="flex-1" />
      <CardContent>
        <div className="space-y-4">
          <div className="space-y-2">
            <label htmlFor="install-target" className="text-sm font-medium text-foreground">
              Machine
            </label>
            <Select value={host} onValueChange={setChosen}>
              <SelectTrigger id="install-target" className="w-full">
                <SelectValue
                  placeholder={available.length > 0 ? 'Choose a machine' : 'No other machine in ~/.ssh/config'}
                />
              </SelectTrigger>
              <SelectContent>
                {available.map((name) => (
                  <SelectItem key={name} value={name}>
                    {name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            {error && <p className="text-xs text-destructive">{error.message}</p>}
          </div>
          <SplitButton
            onClick={() => installAndStart(host)}
            icon={<Download className="h-4 w-4" />}
            disabled={isExecuting || host === ''}
            className="w-full"
            dropdownContent={
              <DropdownMenuItem onClick={openSshConfig}>
                <FileEdit className="mr-2 h-4 w-4" />
                Edit SSH Config
              </DropdownMenuItem>
            }
          >
            Install and start
          </SplitButton>
        </div>
      </CardContent>
    </Card>
  )
}
