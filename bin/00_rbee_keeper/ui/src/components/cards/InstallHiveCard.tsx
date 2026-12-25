// Puts a hive on another machine, or another version of it. None is contacted until one is chosen.

import {
  Button,
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@rbee/ui/atoms'
import { Download, RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { LOCALHOST, useInstall, useLastInstall, useMachines, useSshHosts } from '@/services/services'
import { ErrorAlert } from '../ErrorAlert'

export function InstallHiveCard() {
  const { data: machines = [] } = useMachines()
  const { data: hosts = [], error: unread, refetch } = useSshHosts()
  const last = useLastInstall()
  const [chosen, setChosen] = useState<string>()
  // The choice stays until its install worked, or its error is forgotten.
  const host = chosen ?? (last && last.status !== 'success' ? last.name : '')
  const { install, busy } = useInstall(host)
  const installing = last?.status === 'pending'

  const names = new Set([...hosts, ...machines.map(({ name }) => name)])
  names.delete(LOCALHOST)
  const error = (last?.name === host && last.error) || unread

  return (
    <Card role="region" aria-label="Install Hive" className="w-80 min-h-80 max-w-sm flex flex-col">
      <CardHeader>
        <CardTitle>Install Hive</CardTitle>
        <CardDescription>
          Install and start a hive on another machine, over ssh. A hive that is there gets the version of this app
        </CardDescription>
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
            <Select value={host} onValueChange={setChosen} disabled={installing}>
              <SelectTrigger id="install-target" className="w-full">
                <SelectValue placeholder={names.size > 0 ? 'Choose a machine' : 'No other machine in ~/.ssh/config'} />
              </SelectTrigger>
              <SelectContent>
                {[...names].map((name) => (
                  <SelectItem key={name} value={name}>
                    {name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          {error && <ErrorAlert error={error} />}
          <Button
            onClick={() => {
              install()
              setChosen(undefined)
            }}
            disabled={installing || busy || host === ''}
            className="w-full"
          >
            <Download className="h-4 w-4" />
            {installing ? 'Installing' : 'Install and start'}
          </Button>
        </div>
      </CardContent>
    </Card>
  )
}
