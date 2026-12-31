import {
  ArrowRight, ArrowUp, Check, ChevronDown, ChevronLeft, ChevronRight, CircleAlert, Clock, Cpu, Download, Eye, File, Flag, Folder,
  Gift, Globe, Grid3x3, Key, Layers, Library, Lightbulb, LoaderCircle, Menu, MessageSquare, Minus, Palette, PanelLeft, Pause, Play, Plus,
  RefreshCw, RotateCcw, ScrollText, Search, Settings, SkipBack, SkipForward, SlidersHorizontal, Square, Star, Terminal, Trash2,
  TriangleAlert, Undo2, User, X, type LucideIcon,
} from "lucide-react";

const ICONS = {
  panel: PanelLeft, plus: Plus, library: Library, menu: Menu, chat: MessageSquare, min: Minus, max: Square, x: X, undo: Undo2, flag: Flag,
  skip: ArrowRight, bulb: Lightbulb, layers: Layers, up: ArrowUp, down: ChevronDown, cpu: Cpu, grid: Grid3x3, scroll: ScrollText,
  warn: TriangleAlert, alert: CircleAlert, check: Check, star: Star, minus: Minus, play: Play, pause: Pause, first: SkipBack,
  prev: ChevronLeft, next: ChevronRight, last: SkipForward, search: Search, dl: Download, globe: Globe, user: User, folder: Folder,
  file: File, sliders: SlidersHorizontal, terminal: Terminal, key: Key, eye: Eye, clock: Clock, palette: Palette, stop: Square,
  spinner: LoaderCircle, retry: RefreshCw, back: RotateCcw, trash: Trash2, settings: Settings, gift: Gift,
} satisfies Record<string, LucideIcon>;
export type IconName = keyof typeof ICONS;

/** Decoration only: the button or text around it carries the name. */
export function Icon({ name, className = "" }: { name: IconName; className?: string }) {
  const Shape = ICONS[name];
  return <Shape className={`go-icon ${name === "spinner" ? "go-spin" : ""} ${className}`} aria-hidden="true" />;
}
