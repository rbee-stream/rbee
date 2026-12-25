import { SidebarProvider } from '@rbee/ui/atoms'
import { BrowserRouter, Route, Routes } from 'react-router-dom'
import { Shell } from './components/Shell'
import HelpPage from './pages/HelpPage'
import { MachinePage, QueenPage } from './pages/ServicePage'
import ServicesPage from './pages/ServicesPage'

export default function App() {
  return (
    <BrowserRouter>
      <SidebarProvider>
        <Shell>
          <Routes>
            <Route path="/" element={<ServicesPage />} />
            <Route path="/queen" element={<QueenPage />} />
            <Route path="/hive/:name" element={<MachinePage />} />
            <Route path="/help" element={<HelpPage />} />
          </Routes>
        </Shell>
      </SidebarProvider>
    </BrowserRouter>
  )
}
