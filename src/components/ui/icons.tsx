import {
  ArrowClockwise,
  ArrowCounterClockwise,
  ArrowLineUp,
  ArrowsLeftRight,
  ArrowSquareOut,
  ArrowUUpLeft,
  ArrowUUpRight,
  Bell as PhBell,
  Broadcast,
  CaretDown,
  CaretLeft,
  CaretRight,
  Check as PhCheck,
  CheckCircle,
  CheckSquare,
  CircleDashed as PhCircleDashed,
  CircleHalf,
  ClipboardText,
  Clock as PhClock,
  ClockCounterClockwise,
  Compass as PhCompass,
  Copy as PhCopy,
  DeviceMobile,
  DotsSixVertical,
  Download as PhDownload,
  Export as PhExport,
  Eye as PhEye,
  File as PhFile,
  FileAudio as PhFileAudio,
  FileImage as PhFileImage,
  FilePlus as PhFilePlus,
  FileVideo as PhFileVideo,
  FilmSlate,
  FilmStrip,
  Folder as PhFolder,
  FolderOpen as PhFolderOpen,
  Gauge as PhGauge,
  GearSix,
  Globe as PhGlobe,
  Heart as PhHeart,
  House as PhHouse,
  Image as PhImage,
  ImageBroken,
  Images as PhImages,
  Info as PhInfo,
  Keyboard as PhKeyboard,
  Link as PhLink,
  MagnetStraight,
  MagnifyingGlass,
  MagnifyingGlassMinus,
  MagnifyingGlassPlus,
  Moon as PhMoon,
  MusicNotes,
  Palette as PhPalette,
  Pause as PhPause,
  Play as PhPlay,
  Playlist,
  Plugs,
  Plus as PhPlus,
  Pulse,
  PuzzlePiece,
  QrCode as PhQrCode,
  Queue,
  Scissors as PhScissors,
  ShareNetwork,
  ShieldCheck as PhShieldCheck,
  SkipBack,
  SkipForward,
  SlidersHorizontal,
  Sparkle,
  Square as PhSquare,
  SquaresFour,
  Subtitles as PhSubtitles,
  Sun as PhSun,
  Trash as PhTrash,
  VideoCamera,
  Warning,
  WarningCircle,
  Waveform,
  WifiSlash,
  Wrench as PhWrench,
  X as PhX,
  type Icon as PhosphorIcon,
  type IconWeight,
} from '@phosphor-icons/react';
import type { ComponentPropsWithoutRef } from 'react';

type IconProps = Omit<ComponentPropsWithoutRef<'svg'>, 'width' | 'height'> & {
  size?: number;
  /** Swaps to the filled glyph, for the selected entry in a nav or tab bar. */
  active?: boolean;
};

/**
 * Bold under 28px, where the regular 1.5/24 stroke goes faint at 100% scaling;
 * duotone for the large empty-state glyphs.
 */
function icon(Glyph: PhosphorIcon, fixed?: IconWeight) {
  return function Icon({ size = 20, active = false, ...props }: IconProps) {
    const weight = fixed ?? (active ? 'fill' : size >= 28 ? 'duotone' : 'bold');
    return <Glyph aria-hidden="true" focusable="false" size={size} weight={weight} {...props} />;
  };
}

export type IconComponent = ReturnType<typeof icon>;

export const House = icon(PhHouse);
export const Download = icon(PhDownload);
export const Film = icon(FilmSlate);
export const Settings = icon(GearSix);
export const Info = icon(PhInfo);

export const Check = icon(PhCheck);
export const X = icon(PhX);
export const Plus = icon(PhPlus);
export const ChevronDown = icon(CaretDown);
export const ChevronLeft = icon(CaretLeft);
export const ChevronRight = icon(CaretRight);
export const ExternalLink = icon(ArrowSquareOut);
export const MoveToTop = icon(ArrowLineUp);
export const Export = icon(PhExport);
export const Share = icon(ShareNetwork);
export const Link = icon(PhLink);
export const Copy = icon(PhCopy);
export const Clipboard = icon(ClipboardText);
export const Trash = icon(PhTrash);
export const Retry = icon(ArrowClockwise);
export const Reset = icon(ArrowCounterClockwise);
export const Undo = icon(ArrowUUpLeft);
export const Redo = icon(ArrowUUpRight);
export const Convert = icon(ArrowsLeftRight);

export const Search = icon(MagnifyingGlass);
export const SearchX = icon(MagnifyingGlass);
export const ZoomIn = icon(MagnifyingGlassPlus);
export const ZoomOut = icon(MagnifyingGlassMinus);

export const Play = icon(PhPlay, 'fill');
export const Pause = icon(PhPause, 'fill');
export const ToStart = icon(SkipBack, 'fill');
export const ToEnd = icon(SkipForward, 'fill');
export const StepBack = icon(CaretLeft);
export const StepForward = icon(CaretRight);
export const AudioLines = icon(Waveform);
export const Scissors = icon(PhScissors);
export const Magnet = icon(MagnetStraight);
export const GripVertical = icon(DotsSixVertical);

export const Video = icon(VideoCamera);
export const Music = icon(MusicNotes);
export const Image = icon(PhImage);
export const Images = icon(PhImages);
export const ImageOff = icon(ImageBroken);
export const AllMedia = icon(SquaresFour);
export const Animation = icon(FilmStrip);
export const MEDIA_ICONS = { video: Video, audio: Music, image: Image, gif: Animation };
export const Subtitles = icon(PhSubtitles);
export const ListVideo = icon(Queue);
export const ListMusic = icon(Playlist);
export const Eye = icon(PhEye);
export const Heart = icon(PhHeart);
export const Radio = icon(Broadcast);

export const Folder = icon(PhFolder);
export const FolderOpen = icon(PhFolderOpen);
export const File = icon(PhFile);
export const FilePlus = icon(PhFilePlus);
export const FileVideo = icon(PhFileVideo);
export const FileAudio = icon(PhFileAudio);
export const FileImage = icon(PhFileImage);

export const Clock = icon(PhClock);
export const History = icon(ClockCounterClockwise);
export const Bell = icon(PhBell);
export const Activity = icon(Pulse);
export const Gauge = icon(PhGauge);
export const CircleCheck = icon(CheckCircle);
export const CircleDashed = icon(PhCircleDashed);
export const CircleAlert = icon(WarningCircle);
export const TriangleAlert = icon(Warning);
export const Square = icon(PhSquare);
export const SquareCheck = icon(CheckSquare);
export const ShieldCheck = icon(PhShieldCheck);
export const Compass = icon(PhCompass);
export const Globe = icon(PhGlobe);
export const WifiOff = icon(WifiSlash);
export const Unplug = icon(Plugs);
export const Smartphone = icon(DeviceMobile);
export const QrCode = icon(PhQrCode);
export const Keyboard = icon(PhKeyboard);
export const Sliders = icon(SlidersHorizontal);
export const Wrench = icon(PhWrench);
export const Puzzle = icon(PuzzlePiece);
export const Sparkles = icon(Sparkle);
export const Palette = icon(PhPalette);
export const SystemTheme = icon(CircleHalf);
export const Sun = icon(PhSun);
export const Moon = icon(PhMoon);
