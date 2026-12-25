import { Card, CardContent, CardHeader, CardTitle } from '@rbee/ui/atoms'
import { PageContainer } from '@rbee/ui/molecules'
import { OpenLink } from '../components/OpenLink'

const TOPICS = [
  {
    title: 'Queen',
    text: 'The queen gives all your machines one API. Start and stop it on the Services page.',
  },
  {
    title: 'This machine',
    text: 'The localhost hive downloads models and runs workers on this machine. Its own page is under Hives.',
  },
  {
    title: 'Other machines',
    text: 'Install Hive on the Services page puts a hive on a machine that ssh can reach without a password. Machines come from ~/.ssh/config.',
  },
  {
    title: 'When something fails',
    text: 'The card of the service says why. The log on the right keeps it until you close the app.',
  },
]

export default function HelpPage() {
  return (
    <PageContainer title="Help" description="How this app works" padding="lg">
      {TOPICS.map(({ title, text }) => (
        <Card key={title}>
          <CardHeader>
            <CardTitle>{title}</CardTitle>
          </CardHeader>
          <CardContent>
            <p className="text-sm text-muted-foreground">{text}</p>
          </CardContent>
        </Card>
      ))}
      <OpenLink url="https://docs.rbee.stream" title="Documentation" />
    </PageContainer>
  )
}
