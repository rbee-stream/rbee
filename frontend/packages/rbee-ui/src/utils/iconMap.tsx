// TEAM-XXX: Icon mapping utility for SSG-compatible icon props
// Maps string icon names to Lucide React components
// This allows passing icon names as strings in props instead of JSX elements

import {
  Activity,
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  Banknote,
  BarChart,
  BookOpen,
  Brain,
  Briefcase,
  Bug,
  Building,
  Calendar,
  Check,
  CheckCircle,
  Clock,
  Cloud,
  Code,
  Cpu,
  createLucideIcon,
  Database,
  DollarSign,
  Eye,
  Factory,
  FileCheck,
  FileCode,
  FileSearch,
  FileText,
  FileX,
  FlaskConical,
  Gamepad,
  Gauge,
  GitBranch,
  GitPullRequest,
  Globe,
  GraduationCap,
  Heart,
  Home,
  Home as HomeIcon,
  Image,
  KeyRound,
  Landmark,
  Laptop,
  Layers,
  Lock,
  type LucideIcon,
  MemoryStick,
  MessageSquare,
  Mic,
  Monitor,
  Network,
  RefreshCw,
  Rocket,
  Scale,
  Search,
  Server,
  Settings,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Shuffle,
  Sliders,
  Sparkles,
  Star,
  Target,
  Terminal,
  TestTube,
  Timer,
  TrendingDown,
  TrendingUp,
  Users,
  Wifi,
  Workflow,
  Wrench,
  X,
  XCircle,
  Zap,
} from 'lucide-react'

// Lucide has no brand icons since version 1. This is its last one.
const Github = createLucideIcon('github', [
  [
    'path',
    {
      d: 'M15 22v-4a4.8 4.8 0 0 0-1-3.5c3 0 6-2 6-5.5.08-1.25-.27-2.48-1-3.5.28-1.15.28-2.35 0-3.5 0 0-1 0-3 1.5-2.64-.5-5.36-.5-8 0C6 2 5 2 5 2c-.3 1.15-.3 2.35 0 3.5A5.403 5.403 0 0 0 4 9c0 3.5 3 5.5 6 5.5-.39.49-.68 1.05-.85 1.65-.17.6-.22 1.23-.15 1.85v4',
      key: 'tonef',
    },
  ],
  ['path', { d: 'M9 18c-4.51 2-5-2-7-2', key: '9comsn' }],
])

export type IconName =
  | 'Activity'
  | 'AlertCircle'
  | 'AlertTriangle'
  | 'ArrowRight'
  | 'Banknote'
  | 'BarChart'
  | 'BookOpen'
  | 'Brain'
  | 'Briefcase'
  | 'Bug'
  | 'Building'
  | 'Calendar'
  | 'Check'
  | 'CheckCircle'
  | 'Clock'
  | 'Cloud'
  | 'Code'
  | 'Cpu'
  | 'Database'
  | 'DollarSign'
  | 'Eye'
  | 'Factory'
  | 'FileCheck'
  | 'FileCode'
  | 'FileSearch'
  | 'FileText'
  | 'FileX'
  | 'FlaskConical'
  | 'Gamepad'
  | 'Gauge'
  | 'GitBranch'
  | 'GitPullRequest'
  | 'Github'
  | 'Globe'
  | 'GraduationCap'
  | 'Heart'
  | 'Home'
  | 'HomeIcon'
  | 'Image'
  | 'KeyRound'
  | 'Landmark'
  | 'Laptop'
  | 'Layers'
  | 'Lock'
  | 'MemoryStick'
  | 'MessageSquare'
  | 'Mic'
  | 'Monitor'
  | 'Network'
  | 'RefreshCw'
  | 'Rocket'
  | 'Scale'
  | 'Search'
  | 'Server'
  | 'Settings'
  | 'Shield'
  | 'ShieldAlert'
  | 'ShieldCheck'
  | 'Shuffle'
  | 'Sliders'
  | 'Sparkles'
  | 'Star'
  | 'Target'
  | 'Terminal'
  | 'TestTube'
  | 'Timer'
  | 'TrendingDown'
  | 'TrendingUp'
  | 'Users'
  | 'Wifi'
  | 'Workflow'
  | 'Wrench'
  | 'X'
  | 'XCircle'
  | 'Zap'

const iconMap: Record<IconName, LucideIcon> = {
  Activity,
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  Banknote,
  BarChart,
  BookOpen,
  Brain,
  Briefcase,
  Bug,
  Building,
  Calendar,
  Check,
  CheckCircle,
  Clock,
  Cloud,
  Code,
  Cpu,
  Database,
  DollarSign,
  Eye,
  Factory,
  FileCheck,
  FileCode,
  FileSearch,
  FileText,
  FileX,
  FlaskConical,
  Gamepad,
  Gauge,
  GitBranch,
  GitPullRequest,
  Github,
  Globe,
  GraduationCap,
  Heart,
  Home,
  HomeIcon,
  Image,
  KeyRound,
  Landmark,
  Laptop,
  Layers,
  Lock,
  MemoryStick,
  MessageSquare,
  Mic,
  Monitor,
  Network,
  RefreshCw,
  Rocket,
  Scale,
  Search,
  Server,
  Settings,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Shuffle,
  Sliders,
  Sparkles,
  Star,
  Target,
  Terminal,
  TestTube,
  Timer,
  TrendingDown,
  TrendingUp,
  Users,
  Wifi,
  Workflow,
  Wrench,
  X,
  XCircle,
  Zap,
}

/**
 * Get a Lucide icon component by name
 * @param name - Icon name
 * @returns Lucide icon component
 */
export function getIcon(name: IconName): LucideIcon {
  return iconMap[name]
}

/**
 * Render an icon by name with optional className
 * @param name - Icon name
 * @param className - Optional CSS classes
 * @returns React element
 */
export function renderIcon(name: IconName, className?: string) {
  const Icon = getIcon(name)
  return <Icon className={className} />
}
