import { AnimatePresence, motion, useReducedMotionConfig } from 'motion/react';
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';

import { ShareDialog } from '@/components/downloads/ShareDialog';
import { IntroBoundary } from '@/components/intro/IntroBoundary';
import { WelcomeScreen } from '@/components/intro/WelcomeScreen';
import { markTour } from '@/components/tour/steps';
import { Background } from '@/components/layout/Background';
import { BottomNav, PHONE_TABS } from '@/components/layout/BottomNav';
import { MediaTitle, type MediaRoute } from '@/components/layout/MediaSwitch';
import { TitleTabsHosted } from '@/components/ui/TitleTabs';
import { NAV_ORDER, Sidebar, type Route } from '@/components/layout/Sidebar';
import { ROUTE_TITLES, Topbar } from '@/components/layout/Topbar';
import { DesktopUpdater } from '@/components/updates/DesktopUpdater';
import { TransferLinkPrompt } from '@/components/settings/TransferLinkPrompt';
import { transferLinkIn, type TransferLink } from '@/components/settings/phoneTransfer';
import { PackageMovePrompt } from '@/components/updates/PackageMovePrompt';
import { packageMove, type PackageMove } from '@/components/updates/packageMove';
import { UpdatePrompt } from '@/components/updates/UpdatePrompt';
import type { UrlInputHandle } from '@/components/home/UrlInput';
import type { HomeRequest } from '@/pages/HomePage';
import { openLayers, onLayersChange } from '@/hooks/useBackLayer';
import { useClipboardMonitor } from '@/hooks/useClipboardMonitor';
import { useHotkeys } from '@/hooks/useHotkeys';
import { useTaskbarProgress } from '@/hooks/useTaskbarProgress';
import { cn } from '@/lib/cn';
import { homeFromHandoff } from '@/lib/handoff';
import {
  PHONE_SCREEN,
  PHONE_TAB_BAR,
  PHONE_TITLE_BAR,
  SCREEN,
  type PhoneMove,
} from '@/lib/motion';
import { IS_MOBILE } from '@/lib/platform';
import { effectiveUiStyle } from '@/lib/uiStyle';
import { useTranslation } from '@/i18n';
import { quickRequest } from '@/lib/quickRequest';
import { extractFirstUrl } from '@/lib/url';
import { AboutPage } from '@/pages/AboutPage';
import { ConvertPage } from '@/pages/ConvertPage';
import {
  DownloadsPage,
  DownloadsTitle,
  QueueEndingDialog,
  showDownloadsSegment,
  type DownloadsRoute,
} from '@/pages/DownloadsPage';
import { EditorPage } from '@/pages/EditorPage';
import { HistoryPage } from '@/pages/HistoryPage';
import { HomePage } from '@/pages/HomePage';
import { SubscriptionsPage } from '@/pages/SubscriptionsPage';
import { SettingsPage, type SettingsSection } from '@/pages/SettingsPage';
import * as ipc from '@/services/ipc';
import { useAnalysisStore } from '@/stores/useAnalysisStore';
import { selectConvertInFlight, useConvertStore } from '@/stores/useConvertStore';
import { selectEditing, useEditorStore } from '@/stores/useEditorStore';
import { selectInFlightCount, useQueueStore } from '@/stores/useQueueStore';
import { useSettingsStore } from '@/stores/useSettingsStore';
import { useToolsStore } from '@/stores/useToolsStore';
import { ONBOARDING_VERSION, type Handoff, type HotkeyAction, type ToolsState } from '@/types';

const SIDEBAR_COLLAPSED_KEY = 'ud.sidebar.collapsed';
const EMPTY_HOTKEYS = {} as Record<HotkeyAction, string>;

// Fetched only when it is about to play: the film and the player that draws it
// are the phone's first run and nothing else, and have no place in the bundle
// every later launch loads.
const IntroScreen = lazy(() =>
  import('@/components/intro/IntroScreen').then((module) => ({ default: module.IntroScreen })),
);

interface NavState {
  route: Route;
  /** A section of Settings opened on its own page, which only a phone does. */
  section: SettingsSection | null;
  /**
   * The phone's tab this screen belongs to. For a tab it is the route itself;
   * About is opened over whichever tab is showing, which stays selected in the
   * bar beneath it and is where Back returns. The desktop has no use for it
   * and keeps it equal to the route.
   */
  tab: Route;
  /**
   * On a phone, the editor with a clip open in it, which has the whole screen.
   * It is a level of its own, one entry above the editor's tab, so the Back
   * gesture closes the clip rather than leaving the tab. Never set on the
   * desktop. Kept on the record of where the history stands (`navRef`) rather
   * than drawn from it: the screen reads the store for itself.
   */
  editing?: boolean;
}

type NavRequest = Pick<NavState, 'route' | 'section'>;

/** The screens that share one title as tabs, in the order the tabs read. */
const TITLE_TABS: readonly (readonly Route[])[] = [
  ['editor', 'convert'],
  ['downloads', 'history', 'subscriptions'],
];

/** 1 when `to` is a tab right of `from` in the same title, -1 left of it, 0 otherwise. */
function titleTabSide(from: Route, to: Route): number {
  for (const tabs of TITLE_TABS) {
    const [a, b] = [tabs.indexOf(from), tabs.indexOf(to)];
    if (a >= 0 && b >= 0 && a !== b) return b > a ? 1 : -1;
  }
  return 0;
}

const HOME: NavState = { route: 'home', section: null, tab: 'home' };

/** A page the phone opens over a tab rather than in its place. */
function isOver(state: NavState): boolean {
  return state.route !== state.tab || state.section != null;
}

function sameScreen(a: NavState, b: NavState): boolean {
  return (
    a.route === b.route &&
    a.section === b.section &&
    a.tab === b.tab &&
    Boolean(a.editing) === Boolean(b.editing)
  );
}

/**
 * The history entries a phone screen stands on, Home first: Home is the entry
 * the webview loaded with, then the tab when it is not Home, then a page
 * opened over the tab -- or the editor at work, over its own.
 */
function stackOf(state: NavState): NavState[] {
  const stack = [HOME];
  if (state.tab !== 'home') stack.push({ route: state.tab, section: null, tab: state.tab });
  if (isOver(state) || state.editing) stack.push(state);
  return stack;
}

/**
 * Which way the phone's screens move for a change: along the bar between tabs,
 * and in and out for a page opened over one.
 */
function moveBetween(from: NavState, to: NavState): PhoneMove {
  if (from.tab !== to.tab) {
    return PHONE_TABS.indexOf(to.tab) > PHONE_TABS.indexOf(from.tab) ? 'next' : 'previous';
  }
  // Edit and Convert share a tab and the switch at its top.
  if ((from.route === 'editor' && to.route === 'convert') || (from.route === 'convert' && to.route === 'editor')) {
    return 'beside';
  }
  if (isOver(to)) return 'push';
  if (isOver(from)) return 'pop';
  return 'none';
}

/**
 * Where a request lands on the phone, which has fewer places than the desktop:
 * History is the second half of Downloads there, and About opens over the tab
 * that is showing.
 */
function phoneState(requested: NavRequest, current: NavState): NavState {
  if (requested.route === 'history' || requested.route === 'subscriptions') {
    return { route: 'downloads', section: null, tab: 'downloads' };
  }
  if (requested.route === 'about') return { route: 'about', section: null, tab: current.tab };
  // Convert is the other half of Edit's tab.
  if (requested.route === 'convert') return { route: 'convert', section: null, tab: 'editor' };
  return {
    route: requested.route,
    section: requested.route === 'settings' ? requested.section : null,
    tab: requested.route,
    // Clips left open by a screen that took the user away are still open, and
    // coming back finds the editor at work -- with its own entry to Back out of.
    editing: requested.route === 'editor' && selectEditing(useEditorStore.getState()),
  };
}

/**
 * A level the phone stands on, and the history entry it is given: a screen,
 * and how many layers -- dialogs, menus (see useBackLayer) -- are open over
 * it. A screen's own level has none.
 */
interface Level extends NavState {
  layer: number;
}

function sameLevel(a: Level, b: Level): boolean {
  return sameScreen(a, b) && a.layer === b.layer;
}

/** The screen's levels (see `stackOf`), then one for each layer open over it. */
function levelsOf(state: NavState): Level[] {
  const levels: Level[] = stackOf(state).map((entry) => ({ ...entry, layer: 0 }));
  const top = levels[levels.length - 1]!;
  for (let layer = 1; layer <= openLayers().length; layer += 1) levels.push({ ...top, layer });
  return levels;
}

/**
 * The webview's history as the app wrote it.
 *
 * Chromium's system Back skips an entry the page left untouched -- the one
 * under an entry pushed with no touch since the last -- and with nothing left
 * it will land on, it closes the app. One touch buys one entry. So an entry
 * is only ever pushed on a touch; without one the app steps forward onto an
 * entry it wrote before, if there is one ahead, and relabels it; and failing
 * that the level goes unwritten, and the Back that reaches it is answered all
 * the same (see `onPop`). Stepping through the history and relabelling the
 * entry in hand are always allowed.
 *
 * Which of the browser's changes count as the history changing is not
 * written down anywhere dependable, so every one counts here: a push, a
 * relabel, a landing. Too strict costs nothing a user can see; too lenient
 * costs the app.
 */
interface PhoneHistory {
  /** Every entry the app wrote, Home's first; those past `index` are ahead. */
  entries: Level[];
  /** The entry the webview stands on. */
  index: number;
  /** Where a step the app took through the history will land, until it has. */
  landing: number | null;
  /** Whether the page has been touched since the history last changed. */
  touched: boolean;
}

function pushLevel(history: PhoneHistory, level: Level) {
  const at = history.index + 1;
  window.history.pushState({ ...level, at }, '');
  history.entries.length = at;
  history.entries.push(level);
  history.index = at;
  history.touched = false;
}

function relabel(history: PhoneHistory, level: Level) {
  window.history.replaceState({ ...level, at: history.index }, '');
  history.entries[history.index] = level;
  history.touched = false;
}

/**
 * Bring the webview's history to the levels the phone stands on, writing only
 * what differs. A step through it is asynchronous: `landing` holds where it
 * will land, nothing is written meanwhile, and the landing writes the rest for
 * wherever the app has got to by then. Written against entries about to go, a
 * move made in between -- two taps in quick succession -- left an entry for
 * one tab under another, and Back went to the wrong screen.
 */
function writeHistory(history: PhoneHistory, want: Level[]) {
  if (history.landing != null) return;
  const { entries, index } = history;
  let shared = 1;
  while (shared <= index && shared < want.length && sameLevel(entries[shared]!, want[shared]!)) {
    shared += 1;
  }

  if (shared <= index) {
    // Back to the last entry that stays -- or to the one above it, when a
    // level is arriving to take its place.
    const land = shared < want.length ? shared : shared - 1;
    if (land < index) {
      history.landing = land;
      window.history.go(land - index);
      return;
    }
    // Across: the one entry that goes is the one the first to come relabels.
    relabel(history, want[index]!);
  }

  for (let at = history.index + 1; at < want.length; at += 1) {
    if (history.touched) {
      pushLevel(history, want[at]!);
    } else if (at < history.entries.length) {
      // The landing relabels it, if it stood for something else.
      history.landing = at;
      window.history.forward();
      return;
    } else {
      return;
    }
  }
}

export function App() {
  const { t } = useTranslation();
  const settings = useSettingsStore((state) => state.settings);
  const settingsLoading = useSettingsStore((state) => state.loading);
  const loadSettings = useSettingsStore((state) => state.load);
  const updateSettings = useSettingsStore((state) => state.update);
  const applyExternalSettings = useSettingsStore((state) => state.applyExternal);

  const loadQueue = useQueueStore((state) => state.load);
  const replaceQueue = useQueueStore((state) => state.replace);
  const applyProgress = useQueueStore((state) => state.applyProgress);
  const setQueueOutlook = useQueueStore((state) => state.setOutlook);

  const loadConversions = useConvertStore((state) => state.load);
  const replaceConversions = useConvertStore((state) => state.replace);
  const applyConvertProgress = useConvertStore((state) => state.applyProgress);

  const applyExport = useEditorStore((state) => state.applyExport);
  const applyFetch = useEditorStore((state) => state.applyFetch);
  const applyTimeline = useEditorStore((state) => state.applyTimeline);

  const tools = useToolsStore((state) => state.tools);
  const loadTools = useToolsStore((state) => state.load);
  const applyTools = useToolsStore((state) => state.apply);
  const setInstallProgress = useToolsStore((state) => state.setInstallProgress);

  const setUrl = useAnalysisStore((state) => state.setUrl);
  const analyze = useAnalysisStore((state) => state.analyze);
  const setClipboardSuggestion = useAnalysisStore((state) => state.setClipboardSuggestion);

  // What is on screen, and on a phone which way it came: the two change
  // together, so the screen that leaves and the one that arrives agree on it.
  const [{ nav, move }, setShown] = useState<{ nav: NavState; move: PhoneMove }>({
    nav: HOME,
    move: 'none',
  });
  const route = nav.route;
  // Which way the desktop's screen moves: sideways between tabs of one title,
  // by the side the new tab is on. Worked out when the route changes, so the
  // screen leaving and the one arriving are told the same.
  const shownRouteRef = useRef(route);
  const sideRef = useRef(0);
  if (shownRouteRef.current !== route) {
    sideRef.current = titleTabSide(shownRouteRef.current, route);
    shownRouteRef.current = route;
  }
  const screenSide = sideRef.current;
  // The phone's slides are written as a whole `transform`, which the reduced
  // motion of `MotionConfig` does not reach -- it stills `x` and `scale`, not
  // a transform string -- so the system's own setting is asked here, and a
  // screen then only fades, as the desktop's does under it.
  const stillScreens = useReducedMotionConfig() ?? false;
  const phoneMove: PhoneMove = stillScreens ? 'none' : move;
  const [collapsed, setCollapsed] = useState(
    () => localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === '1',
  );
  const urlInputRef = useRef<UrlInputHandle | null>(null);
  // What a shortcut asked Home to do. Home carries it out once it is on
  // screen, which from another screen is only after the screen change: a
  // timer started with the request fired while the last screen was still
  // leaving, and focused a field that did not exist yet.
  const [homeRequest, setHomeRequest] = useState<HomeRequest | null>(null);
  const askHome = useCallback((kind: HomeRequest['kind']) => {
    setHomeRequest((previous) => ({ kind, id: (previous?.id ?? 0) + 1 }));
  }, []);
  const mainRef = useRef<HTMLElement | null>(null);
  // The intro played again from About, which a first run does not need.
  const [introReplay, setIntroReplay] = useState(false);
  const [introDone, setIntroDone] = useState(false);
  // Session guard so a failed settings save or an incoming shared link does not loop onboarding.
  const [setupDone, setSetupDone] = useState(false);
  const [setupReplay, setSetupReplay] = useState(false);

  // A screen always opens at its top. The desktop's scroller outlives the
  // screen inside it, so without this, arriving at Downloads from halfway down
  // History put the user halfway down Downloads -- past the header, with no
  // indication that anything was above. A phone gives every screen a scroller
  // of its own, which starts at the top by being new.
  useEffect(() => {
    mainRef.current?.scrollTo({ top: 0 });
  }, [route, nav.section]);

  // On a phone the system Back gesture has to step back through the app, not
  // leave it: the webview goes back in its history when it can, so each level
  // below Home is given one entry (see `levelsOf`) -- the tab, a page opened
  // over it (About, or a section of Settings), and whatever dialog or menu is
  // open on top. Back closes the dialog, then returns from the page to its
  // tab, then from the tab to Home, and Back from Home leaves the app.
  //
  // Moving up a level has to go back through history as well, or a later Back
  // would revisit the entries left behind: a dialog closed by its own button
  // takes its entry with it, or the next Back would land on the screen already
  // showing and do nothing. The desktop writes no history at all.
  const navRef = useRef<NavState>(HOME);
  const historyRef = useRef<PhoneHistory>({
    entries: [{ ...HOME, layer: 0 }],
    index: 0,
    landing: null,
    touched: false,
  });
  // Set while Back is closing a layer: the layer leaving is heard as a change
  // like any other, and the history is written once the Back is answered.
  const answeringRef = useRef(false);
  // What Back means while the editor is at work, which only the editor knows:
  // it fills this in for as long as a clip is open (see EditorPage).
  const editorBackRef = useRef<(() => void) | null>(null);

  const navigate = useCallback((requested: NavRequest) => {
    const current = navRef.current;
    if (IS_MOBILE && requested.route === 'history') showDownloadsSegment('history');
    if (IS_MOBILE && requested.route === 'subscriptions') showDownloadsSegment('subscriptions');
    const next: NavState = IS_MOBILE
      ? phoneState(requested, current)
      : {
          route: requested.route,
          section: requested.route === 'settings' ? requested.section : null,
          tab: requested.route,
        };
    if (sameScreen(next, current)) return;
    navRef.current = next;
    setShown({ nav: next, move: IS_MOBILE ? moveBetween(current, next) : 'none' });
    if (IS_MOBILE) writeHistory(historyRef.current, levelsOf(next));
  }, []);

  const setRoute = useCallback((next: Route) => navigate({ route: next, section: null }), [navigate]);
  const setSettingsSection = useCallback(
    (section: SettingsSection | null) => navigate({ route: 'settings', section }),
    [navigate],
  );
  const openAbout = useCallback(() => setRoute('about'), [setRoute]);
  /** Back from a page opened over a tab, from the page's own Back button. */
  const closeOver = useCallback(() => setRoute(navRef.current.tab), [setRoute]);

  // A download just started is the thing to look at, whichever half of the
  // phone's Downloads was open last.
  const goToDownloads = useCallback(() => {
    showDownloadsSegment('active');
    setRoute('downloads');
  }, [setRoute]);

  // The desktop's Downloads entry goes back to whichever of its three tabs
  // was shown last; the first time, to the running downloads if there are
  // any to finish, and to the history if not.
  const downloadsTabRef = useRef<Route | null>(null);
  useEffect(() => {
    if (route === 'downloads' || route === 'history' || route === 'subscriptions') {
      downloadsTabRef.current = route;
    }
  }, [route]);
  const navigateFromSidebar = useCallback(
    (next: Route) => {
      if (next !== 'downloads') return setRoute(next);
      const unfinished = useQueueStore
        .getState()
        .tasks.some((task) => !['completed', 'failed', 'canceled'].includes(task.status));
      setRoute(downloadsTabRef.current ?? (unfinished ? 'downloads' : 'history'));
    },
    [setRoute],
  );

  useEffect(() => {
    if (!IS_MOBILE) return;
    const history = historyRef.current;

    // What the browser counts as the user acting on the page: a mouse button
    // going down, a finger or a pen lifting. Keys are left out -- whether a
    // soft keyboard's count is not something to find out on a user's phone.
    const touch = (event: PointerEvent) => {
      if (!event.isTrusted) return;
      if ((event.type === 'pointerdown') === (event.pointerType === 'mouse')) history.touched = true;
    };

    // A Back takes down one level: the topmost layer, or the editor's work,
    // or the screen. It is decided from what is open rather than from the
    // entry the webview landed on, because the two can differ: a level that
    // arrived with no touch to write it has no entry of its own, and the Back
    // that reaches it lands one further down. Once the level has gone, the
    // history steps forward again to where the app now stands -- forward,
    // never an entry written anew, since a Back is not a touch.
    //
    // Coming back to the editor with clips still open is one such arrival:
    // the tab and the editor at work, two levels from a single tap. Pushing
    // both marked the tab's entry for the system Back to skip, and Back went
    // straight to Home.
    const takeDown = () => {
      const layers = openLayers();
      const top = layers[layers.length - 1];
      if (top) {
        // At once, so the list says whether it went: a dialog busy with
        // something it will not abandon stays, and keeps its entry.
        answeringRef.current = true;
        try {
          flushSync(top.close);
        } finally {
          answeringRef.current = false;
        }
        return;
      }

      const current = navRef.current;
      if (current.editing) {
        // The editor's to answer, and it may not go: there may be edits to
        // ask about first, and the question is a layer of its own.
        (editorBackRef.current ?? useEditorStore.getState().closeAll)();
        navRef.current = { ...current, editing: selectEditing(useEditorStore.getState()) };
        return;
      }

      const levels = stackOf(current);
      const beneath = levels[levels.length - 2];
      if (!beneath) return;
      navRef.current = beneath;
      setShown({ nav: beneath, move: moveBetween(current, beneath) });
    };

    // Each entry carries its place, so a landing says exactly where it is --
    // however many entries the gesture came down, and whether it was the app's
    // own step or the user's Back.
    const onPop = (event: PopStateEvent) => {
      const landed = (event.state as { at?: number } | null)?.at ?? 0;
      const ours = history.landing != null;
      history.index = Math.min(landed, history.entries.length - 1);
      history.landing = null;
      history.touched = false;
      if (!ours) takeDown();
      writeHistory(history, levelsOf(navRef.current));
    };

    const onLayers = () => {
      if (!answeringRef.current) writeHistory(history, levelsOf(navRef.current));
    };

    window.addEventListener('pointerdown', touch, true);
    window.addEventListener('pointerup', touch, true);
    window.addEventListener('popstate', onPop);
    const offLayers = onLayersChange(onLayers);
    return () => {
      window.removeEventListener('pointerdown', touch, true);
      window.removeEventListener('pointerup', touch, true);
      window.removeEventListener('popstate', onPop);
      offLayers();
    };
  }, []);

  // A clip open in the editor gives it the whole phone screen: the title bar
  // and the tab bar step aside (see the render below), and the editor at work
  // becomes a level in the history of its own -- written when the first clip
  // opens, taken back when the last one closes, however that happens.
  const hasClips = useEditorStore(selectEditing);
  const immersive = IS_MOBILE && route === 'editor' && hasClips;
  useEffect(() => {
    if (!IS_MOBILE) return;
    const current = navRef.current;
    if (current.route !== 'editor' || Boolean(current.editing) === immersive) return;
    navRef.current = { ...current, editing: immersive };
    writeHistory(historyRef.current, levelsOf(navRef.current));
  }, [immersive]);

  // -- bootstrap -----------------------------------------------------------

  useEffect(() => {
    void loadSettings();
    void loadQueue();
    void loadConversions();
    void loadTools();
  }, [loadSettings, loadQueue, loadConversions, loadTools]);

  // Event subscriptions. Each `listen` returns an unlisten function that must
  // be awaited before it can be called, hence the promise juggling.
  useEffect(() => {
    const unlisten: Promise<() => void>[] = [
      ipc.onProgress(applyProgress),
      ipc.onQueueChanged(replaceQueue),
      ipc.onQueueOutlook(setQueueOutlook),
      ipc.onToolsChanged(applyTools),
      ipc.onToolProgress(setInstallProgress),
      ipc.onSettingsChanged(applyExternalSettings),
      ipc.onConvertChanged(replaceConversions),
      ipc.onConvertProgress(applyConvertProgress),
      ipc.onExportChanged(applyExport),
      ipc.onFetchChanged(applyFetch),
      ipc.onTimelineChanged(applyTimeline),
      ipc.onNavigate((target) => {
        if (['home', 'downloads', 'convert', 'editor', 'history', 'subscriptions', 'settings', 'about'].includes(target)) {
          setRoute(target as Route);
        }
      }),
    ];

    return () => {
      for (const promise of unlisten) void promise.then((off) => off());
    };
  }, [
    applyProgress,
    replaceQueue,
    applyTools,
    setInstallProgress,
    applyExternalSettings,
    replaceConversions,
    applyConvertProgress,
    applyExport,
    applyFetch,
    applyTimeline,
    setRoute,
  ]);

  // A download that failed only because a tool was missing is retried as soon
  // as that tool appears. The error told the user to install it; having done
  // so, they should not also have to find the task and press Retry -- and
  // before this, a restart was what seemed to fix it.
  const previousTools = useRef<ToolsState | null>(null);
  useEffect(() => {
    const before = previousTools.current;
    previousTools.current = tools;
    if (!before || !tools) return;

    const resolved = new Set<string>();
    if (!before.engine.available && tools.engine.available) resolved.add('engineMissing');
    if (!before.ffmpeg.available && tools.ffmpeg.available) resolved.add('ffmpegMissing');
    if (resolved.size === 0) return;

    for (const task of useQueueStore.getState().tasks) {
      if (task.status === 'failed' && task.error && resolved.has(task.error.code)) {
        void ipc.retryDownload(task.id).catch(() => {});
      }
    }
  }, [tools]);

  // The settings are read when it is called rather than closed over, so the
  // listeners below that hold it are not torn down and set up again -- with a
  // moment between in which nobody is listening -- every time a setting changes.
  const goHomeWithUrl = useCallback(
    (url: string) => {
      setRoute('home');
      setUrl(url);
      const current = useSettingsStore.getState().settings;
      if (!current) return;
      void analyze(url, {
        mode: current.defaultMode,
        quality: current.defaultQuality,
        container: current.defaultContainer,
      });
    },
    [analyze, setUrl, setRoute],
  );

  // A link shared from another app arrives through the Android side, which
  // holds it until asked: once at start-up for the share that launched the
  // app, and again whenever it signals that another one came in.
  const settingsReady = settings != null;
  const [transferLink, setTransferLink] = useState<TransferLink | null>(null);

  // Asked on every launch: either copy can be installed or removed meanwhile.
  const [moving, setMoving] = useState<PackageMove>(null);
  const [moveSeen, setMoveSeen] = useState(false);
  useEffect(() => {
    if (!IS_MOBILE) return;
    void ipc.platformPackageStatus().then((status) => setMoving(packageMove(status)), () => {});
  }, []);
  useEffect(() => {
    if (!IS_MOBILE || !settingsReady) return;
    const take = () => {
      void ipc
        .platformTakeSharedText()
        .then((text) => {
          // A computer's Send to phone code, opened from the camera app.
          const link = text ? transferLinkIn(text) : null;
          if (link) {
            setTransferLink(link);
            setIntroReplay(false);
            setIntroDone(true);
            setSetupDone(true);
            return;
          }
          const url = text ? extractFirstUrl(text) : null;
          if (!url) return;
          const current = useSettingsStore.getState().settings;
          if (current?.quickDownload) {
            void ipc
              .enqueueDownload(
                quickRequest(url, {
                  mode: current.defaultMode,
                  quality: current.defaultQuality,
                  container: current.defaultContainer,
                }),
              )
              .catch(() => goHomeWithUrl(url));
            setRoute('downloads');
          } else {
            goHomeWithUrl(url);
          }
          // A link shared in while the intro plays -- or the still welcome
          // stands in for it -- moves it aside: the user has just done what
          // the film teaches, and is waiting on the link, not on the film.
          // Aside for this session only -- the first run is not marked over,
          // so the next ordinary launch still plays it.
          setIntroReplay(false);
          setIntroDone(true);
          setSetupDone(true);
        })
        .catch(() => {});
    };
    take();
    window.addEventListener(ipc.SHARED_TEXT_EVENT, take);
    return () => window.removeEventListener(ipc.SHARED_TEXT_EVENT, take);
  }, [goHomeWithUrl, setRoute, settingsReady]);

  // A video handed over by the browser extension waits in the bridge's inbox
  // until the app takes it: once at start-up, for the press that launched the
  // app, and again whenever the running app is told another has come in. It
  // opens on Home, analysed, with the default options chosen: İndir in the
  // browser picks the video, and the quality, the watermark and the rest are
  // chosen here, where they always are, before anything is downloaded.
  //
  // Home holds one link at a time, so of several taken at once the last one
  // pressed is the one shown -- the press the user is looking for an answer
  // to. One pull at a time: two at once would race to fill the field. A signal
  // that comes in meanwhile is remembered and answered by one more pull when
  // this one is done.
  const handoffPull = useRef({ busy: false, again: false });
  useEffect(() => {
    if (IS_MOBILE || !settingsReady) return;
    const state = handoffPull.current;

    const show = (handoffs: Handoff[]) => {
      const latest = handoffs[handoffs.length - 1];
      const current = useSettingsStore.getState().settings;
      if (!latest || !current) return;
      // Asked to skip Home: every one of them goes into the queue as the
      // popup previewed it, rather than the last one onto a screen that
      // holds a single link. Subtitles alone still open there, for their
      // language to be seen and changed.
      const subtitles = handoffs.filter((handoff) => handoff.subtitlesOnly).at(-1);
      if (current.quickDownload) {
        for (const handoff of handoffs.filter((handoff) => !handoff.subtitlesOnly)) {
          const { url, options, context } = homeFromHandoff(handoff, current);
          void ipc.enqueueDownload(quickRequest(url, options, context)).catch(() => {});
        }
        if (!subtitles) {
          setIntroReplay(false);
          setIntroDone(true);
          setSetupDone(true);
          setRoute('downloads');
          return;
        }
      }
      const { url, options, context } = homeFromHandoff(current.quickDownload && subtitles ? subtitles : latest, current);
      // Out of the first run's way, as for a link shared in on a phone: the
      // user has just pressed İndir and is waiting on that, not on the
      // welcome. Aside for this session only.
      setIntroReplay(false);
      setIntroDone(true);
      setSetupDone(true);
      setRoute('home');
      setUrl(url);
      void analyze(url, { ...options, outputDir: null }, context);
    };

    const pull = async () => {
      if (state.busy) {
        state.again = true;
        return;
      }
      state.busy = true;
      try {
        do {
          state.again = false;
          const handoffs = await ipc.takeHandoffs().catch((): Handoff[] => []);
          if (handoffs.length > 0) show(handoffs);
        } while (state.again);
      } finally {
        state.busy = false;
      }
    };

    // Listening first and taking second: a handoff written between the two is
    // still in the inbox when the pull reads it, where one written before the
    // listener was in place would have waited for the next press.
    const unlisten = ipc.onHandoff(() => void pull());
    void unlisten.then(
      () => pull(),
      () => pull(),
    );
    return () => {
      void unlisten.then(
        (off) => off(),
        () => {},
      );
    };
  }, [analyze, setRoute, setUrl, settingsReady]);

  // A link on the clipboard is only offered, under the empty field on Home.
  // It takes the user nowhere: they may be in the middle of something else.
  const clipboardOn = settings?.clipboardMonitoring ?? false;
  useClipboardMonitor(clipboardOn, setClipboardSuggestion);

  // Turning the setting off takes the standing offer away with it, instead of
  // leaving a live one on Home for a feature that is no longer on.
  useEffect(() => {
    if (!clipboardOn) setClipboardSuggestion(null);
  }, [clipboardOn, setClipboardSuggestion]);

  const hotkeyHandlers = useMemo(
    () => ({
      // Takes what is on the clipboard to Home and analyses it, from any
      // screen -- it used to only open Home and leave the paste to the user.
      pasteUrl: () => {
        setRoute('home');
        askHome('paste');
      },
      // Whatever Home's next step is: Download when a result is ready, Analyze
      // when a link is waiting in the field, and otherwise the field itself.
      // It is let through while typing so the address field can use it, and
      // in any other field it is left to the field.
      download: () => {
        const typing = document.activeElement?.matches('input, textarea, [contenteditable="true"]');
        if (typing && navRef.current.route !== 'home') return;
        setRoute('home');
        askHome('primary');
      },
      openDownloads: () => setRoute('downloads'),
      openHistory: () => setRoute('history'),
      openSettings: () => setRoute('settings'),
    }),
    [askHome, setRoute],
  );

  // Ctrl+1 ... Ctrl+8: the sidebar's places, top to bottom. The phone has no
  // keyboard to speak of and a different set of places.
  const goToPlace = useCallback(
    (position: number) => {
      const target = NAV_ORDER[position - 1];
      if (!IS_MOBILE && target) setRoute(target);
    },
    [setRoute],
  );

  const filmAllowed =
    IS_MOBILE &&
    !stillScreens &&
    !(settings?.reduceMotion ?? false) &&
    !(settings?.lowResourceMode ?? false);
  const needsSetup =
    settings != null &&
    (!settings.onboardingComplete || (settings.onboardingVersion ?? 0) < ONBOARDING_VERSION);
  const introShown =
    IS_MOBILE &&
    settings != null &&
    (introReplay || (filmAllowed && !settings.onboardingComplete && !introDone));
  const setupShown =
    settings != null && (setupReplay || (needsSetup && !setupDone && !introShown));
  const overlayOpen = introShown || setupShown;

  useHotkeys(
    overlayOpen ? EMPTY_HOTKEYS : (settings?.hotkeys ?? EMPTY_HOTKEYS),
    hotkeyHandlers,
    overlayOpen ? undefined : goToPlace,
  );
  useTaskbarProgress(!IS_MOBILE);

  // Counts, not lists: a count that has not changed does not re-render.
  const inFlight = useQueueStore((state) => selectInFlightCount(state.tasks));
  const converting = useConvertStore((state) => selectConvertInFlight(state.jobs));

  const toggleCollapsed = () => {
    setCollapsed((value) => {
      localStorage.setItem(SIDEBAR_COLLAPSED_KEY, value ? '0' : '1');
      return !value;
    });
  };

  if (settingsLoading || !settings) {
    // Settings gate the theme, so painting before they land would flash the
    // wrong colours. This is a single frame in practice.
    return <div className="h-full bg-bg" />;
  }

  const closeSetup = () => {
    setSetupReplay(false);
    setSetupDone(true);
    if (needsSetup) {
      markTour('done');
      void updateSettings({
        onboardingComplete: true,
        onboardingVersion: ONBOARDING_VERSION,
      });
    }
  };

  const closeIntro = () => {
    setIntroReplay(false);
    setIntroDone(true);
  };
  // A touch of the film pays for its history entry, so the system Back can
  // reach it (see IntroScreen): the film arrived with no touch to write one.
  const touchIntro = () => writeHistory(historyRef.current, levelsOf(navRef.current));

  // Behind every screen, so the accent colours the whole app and not Home
  // alone; its switch and low resource mode take it away, reduce motion only
  // holds it still.
  const backgroundActive = !settings.lowResourceMode && settings.showAnimatedBackground;
  const backgroundMoving = !settings.reduceMotion && !stillScreens;

  // Every screen is at least as tall as its scroller and scrolls past that --
  // except the editor, which is a workspace rather than a page: it is exactly
  // the scroller's height so each of its regions can scroll inside itself.
  // With only a minimum here, the editor's height was its content's, and a tall
  // settings column grew the whole screen and pushed the timeline off the
  // bottom.
  const uiStyle = effectiveUiStyle(settings);
  // The desktop's grouped screens whose switch the shell draws above them:
  // the editor only while nothing is open in it, when it has that header.
  const hostedTabs: 'downloads' | 'media' | null = IS_MOBILE
    ? null
    : route === 'downloads' || route === 'history' || route === 'subscriptions'
      ? 'downloads'
      : route === 'convert' || (route === 'editor' && !hasClips)
        ? 'media'
        : null;
  // HyperOS's dock floats on glass, so a screen scrolls on under it, its last
  // row kept clear by room at the end of the list rather than above the dock.
  // Not the editor, which is exactly the height it is given.
  const dockOverlaid = IS_MOBILE && uiStyle === 'hyperOs' && !immersive && route !== 'editor';
  const showOneUiHeroTitle =
    IS_MOBILE &&
    uiStyle === 'oneUi' &&
    !nav.section &&
    !immersive &&
    route !== 'home' &&
    route !== 'about';
  const fill = cn('flex flex-col', route === 'editor' ? 'h-full' : 'min-h-full');

  const screen = (
    <>
      {route === 'home' && (
        <HomePage
          settings={settings}
          inputRef={urlInputRef}
          request={homeRequest}
          onGoToDownloads={goToDownloads}
          onOpenSubscriptions={() => setRoute('subscriptions')}
          // A section to point at opens Settings already at it; the desktop
          // keeps it for the settings route, and the phone opens it as its page.
          onOpenSettings={(section) => (section ? setSettingsSection(section) : setRoute('settings'))}
        />
      )}
      {route === 'downloads' && <DownloadsPage onGoHome={() => setRoute('home')} onSwitch={setRoute} />}
      {route === 'convert' && <ConvertPage settings={settings} onSwitch={setRoute} />}
      {/* On a phone it answers the Back gesture itself while a clip is open. */}
      {route === 'editor' && (
        <EditorPage settings={settings} onBackRef={editorBackRef} onSwitch={setRoute} />
      )}
      {/* The desktop's alone: a phone sends History to Downloads. */}
      {route === 'history' && <HistoryPage onGoHome={() => setRoute('home')} onSwitch={setRoute} />}
      {route === 'subscriptions' && (
        <SubscriptionsPage onGoHome={() => setRoute('home')} onSwitch={setRoute} />
      )}
      {route === 'settings' && (
        <SettingsPage
          settings={settings}
          section={nav.section}
          onSectionChange={setSettingsSection}
        />
      )}
      {route === 'about' && (
        // Offered only where the film would play on a first run: with motion
        // turned down, the film is not what the app shows.
        <AboutPage
          onPlayIntro={filmAllowed ? () => setIntroReplay(true) : undefined}
          onOpenSetup={() => setSetupReplay(true)}
        />
      )}
    </>
  );

  // Clipped rather than hidden: a hidden overflow is still a scroller that code
  // can move, and the phone's tab bar, slid down out of the way under the
  // editor, is overflow. Bringing a field into view above the keyboard --
  // which Android does for the focused one on its own -- scrolled the whole
  // app up by the bar's height, and it stayed there with the editor's own bar
  // cut off.
  return (
    <div className="flex h-full overflow-clip bg-bg">
      {!IS_MOBILE && (
        <Sidebar
          route={route}
          onNavigate={navigateFromSidebar}
          onOpenActivity={goToDownloads}
          collapsed={collapsed}
          onToggleCollapsed={toggleCollapsed}
          activeCount={inFlight}
          convertingCount={converting}
        />
      )}

      {/* Out of reach while an overlay covers it so focus and screen readers stay inside. */}
      <div className="relative flex min-w-0 flex-1 flex-col" inert={introShown || setupShown}>
        <Background active={backgroundActive} moving={backgroundMoving} />

        {IS_MOBILE ? (
          // The phone's screens pass each other: the one leaving and the one
          // arriving are both on screen for a moment, so each is laid over the
          // same space, and each brings its own bar and its own scroller -- the
          // bar travels with its screen, and the one leaving keeps its place in
          // its list instead of being scrolled to the top of the next.
          <main className="relative z-10 min-h-0 flex-1 overflow-hidden">
            <AnimatePresence custom={phoneMove}>
              <motion.div
                // A section of Settings is a screen of its own, so opening and
                // closing one moves like any page opened over a tab.
                key={nav.section ? `settings/${nav.section}` : route}
                custom={phoneMove}
                variants={PHONE_SCREEN}
                initial="initial"
                animate="animate"
                exit="exit"
                // A page opened over a tab stays above it while either moves.
                style={{ zIndex: isOver(nav) ? 1 : 0 }}
                className="absolute inset-0 flex flex-col"
              >
                {/* A section of Settings brings its own bar, with Back and its
                    name; under the screen's bar that would be two titles.

                    The bar is laid over the screen, and its room is kept in
                    the flow by a spacer: when the editor takes the screen the
                    room is given up at once, so the editor is laid out where
                    it will stay from its first frame, while the bar fades out
                    over it rather than being cut away. */}
                {!nav.section && (
                  <>
                    {!immersive && <div aria-hidden="true" className="h-12 shrink-0" />}
                    <motion.div
                      variants={PHONE_TITLE_BAR}
                      initial={false}
                      animate={immersive ? 'away' : 'shown'}
                      inert={immersive}
                      className="absolute inset-x-0 top-0 z-20"
                    >
                      <Topbar route={route} onOpenAbout={openAbout} onBack={closeOver} uiStyle={uiStyle} />
                    </motion.div>
                  </>
                )}
                <div className="min-h-0 flex-1 overflow-y-auto">
                  <div className={fill}>
                    {showOneUiHeroTitle && (
                      <div className="shrink-0 px-5 pb-4 pt-7">
                        <h2 className="text-[30px] font-bold leading-[1.12] tracking-[-0.03em] text-fg">
                          {t(ROUTE_TITLES[route])}
                        </h2>
                      </div>
                    )}
                    {screen}
                    {dockOverlaid && <div aria-hidden="true" className="h-[76px] shrink-0" />}
                  </div>
                </div>
              </motion.div>
            </AnimatePresence>
          </main>
        ) : (
          <main
            ref={mainRef}
            className="relative z-10 min-h-0 flex-1 overflow-y-auto [scrollbar-gutter:stable]"
          >
            {/* A group's switch, held above its screens so it stays put while
                they change (see TitleTabs); each page keeps an invisible copy
                that holds its place in the header beside the page's actions.
                Entering or leaving the group it moves with the screen; an empty
                stand-in outside a group keeps the wait in step with the screen's. */}
            <AnimatePresence mode="wait">
              <motion.div
                key={hostedTabs ?? 'none'}
                variants={SCREEN}
                initial="initial"
                animate="animate"
                exit="exit"
                className="pointer-events-none absolute inset-x-0 top-0 z-20"
              >
                {hostedTabs && (
                  <div className="mx-auto w-full max-w-[760px] px-6 pt-10">
                    <h1 className="pointer-events-auto w-max text-[28px] font-semibold leading-[1.15]">
                      {hostedTabs === 'downloads' ? (
                        <DownloadsTitle current={route as DownloadsRoute} onSwitch={setRoute} />
                      ) : (
                        <MediaTitle current={route as MediaRoute} onSwitch={setRoute} />
                      )}
                    </h1>
                  </div>
                )}
              </motion.div>
            </AnimatePresence>
            <TitleTabsHosted.Provider value={hostedTabs != null}>
              <AnimatePresence mode="wait" custom={screenSide}>
                <motion.div
                  key={route}
                  custom={screenSide}
                  variants={SCREEN}
                  initial="initial"
                  animate="animate"
                  exit="exit"
                  className={fill}
                >
                  {screen}
                </motion.div>
              </AnimatePresence>
            </TitleTabsHosted.Provider>
          </main>
        )}

        {IS_MOBILE && (
          // The same arrangement at the foot: the bar's room is a spacer that
          // goes the moment the editor takes the screen, and the bar itself
          // slides down out of the way over the editor's lower edge. It stays
          // mounted throughout, only inert while it is away.
          <>
            {!immersive && !dockOverlaid && (
              <div
                aria-hidden="true"
                className={cn('shrink-0', uiStyle === 'hyperOs' ? 'h-[76px]' : 'h-16')}
              />
            )}
            <motion.div
              variants={PHONE_TAB_BAR}
              custom={stillScreens}
              initial={false}
              animate={immersive ? 'away' : 'shown'}
              inert={immersive}
              className="absolute inset-x-0 bottom-0 z-20"
            >
              <BottomNav
                route={nav.tab}
                onNavigate={setRoute}
                activeCount={inFlight}
                convertingCount={converting}
                uiStyle={uiStyle}
              />
            </motion.div>
          </>
        )}
      </div>

      {/* Not while the film is up, first run or replay: a prompt found
          meanwhile would open unseen under it, and a Back meant for the film
          would put the update off instead. One found during a replay opens
          when the film has gone. */}
      {transferLink && <TransferLinkPrompt link={transferLink} onClose={() => setTransferLink(null)} />}
      {moving && !moveSeen && settings.onboardingComplete && !introShown && !setupShown && (
        <PackageMovePrompt move={moving} onClose={() => setMoveSeen(true)} />
      )}
      {IS_MOBILE ? (
        // Once the new copy is installed, the old one would offer it over and
        // over: Android installs it beside, never over.
        settings.onboardingComplete && !introShown && !setupShown && moving !== 'moved' && <UpdatePrompt />
      ) : (
        <>
          <DesktopUpdater />
          <QueueEndingDialog />
        </>
      )}
      {!IS_MOBILE && <ShareDialog />}

      <AnimatePresence>
        {introShown && (
          // Until the film has loaded, the page's own colour, so the app does
          // not show for a moment before it.
          <IntroBoundary key="intro" onFail={closeIntro}>
            <Suspense fallback={<div className="fixed inset-0 z-[900] bg-bg" />}>
              <IntroScreen onDone={closeIntro} onTouch={touchIntro} replay={introReplay} />
            </Suspense>
          </IntroBoundary>
        )}
      </AnimatePresence>
      {setupShown && (
        <WelcomeScreen
          settings={settings}
          onStart={closeSetup}
          replay={setupReplay}
          upgrading={settings.onboardingComplete && !setupReplay}
        />
      )}
    </div>
  );
}
