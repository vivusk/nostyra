import { isMobile } from "./lib/platform-flags";
import { useQuery } from "@tanstack/react-query";
import { commands } from "./api/tauri-commands";
import { useLayoutEffect, useState } from "react";
import { BiosRequiredDialog } from "./components/bios-required-dialog";
import { WebPlayerControls } from "./components/gameplay/web-player-controls";
import { GameReadOverlay } from "./components/game-read-overlay";
import { LaunchingOverlay } from "./components/launching-overlay";
import { NetplayLobbyHost } from "./components/netplay/netplay-lobby-dialog";
import { capabilities, edition } from "./backend";
import { PendingSavesBanner } from "./components/pending-saves-banner";
import { ReconnectFoldersBanner } from "./components/reconnect-folders-banner";
import { ScanProblemsHost } from "./components/scan-problems-dialog";
import { ResumeFlowProvider } from "./components/resume-flow-provider";
import { SidebarNavigation } from "./components/sidebar-navigation";
import { UpdateAvailableBanner } from "./components/update-available-banner";
import { useBackendEventSync } from "./hooks/use-backend-event-sync";
import { useCoreFallbackNotice } from "./hooks/use-core-fallback-notice";
import { useLibrarySummary, useSetupState } from "./hooks/use-library-queries";
import { useLibrarySystems } from "./hooks/use-system-queries";
import { rootPageOf, useNavigation } from "./navigation/navigation-context";
import { NavigationProvider } from "./navigation/navigation-provider";
import { DEFAULT_LIBRARY_VIEW, type RootPage, type Route } from "./navigation/route-types";
import { useAndroidBack } from "./navigation/use-android-back";
import { useBackNavigationKeys } from "./navigation/use-back-navigation-keys";
import { FirstRunSetupPage } from "./pages/first-run-setup-page";
import { GameDetailPage } from "./pages/game-detail-page";
import { HomePage } from "./pages/home-page";
import { LibraryPage } from "./pages/library-page";
import { SettingsPage } from "./pages/settings-page";
import { WhatsNewPage } from "./pages/whats-new-page";

/** Landing page once the library is set up. */
const INITIAL_ROUTE: Route = { page: "home" };

/** First-run setup until a library folder exists; then sidebar + routed pages. */
export function AppShell() {
  useBackendEventSync();
  useCoreFallbackNotice();
  const { data: setup, isPending } = useSetupState();
  const mobile = isMobile(setup);

  const [skipMissing, setSkipMissing] = useState(false);
  const desktop = edition === "desktop" && !!setup && !mobile;
  const paths = useQuery({
    queryKey: ["desktop-setup"],
    queryFn: commands.desktopSetup,
    enabled: desktop,
    staleTime: Infinity,
  });

  useLayoutEffect(() => {
    if (!mobile) return;
    const root = document.documentElement;
    root.setAttribute("data-mobile", "");
    return () => root.removeAttribute("data-mobile");
  }, [mobile]);

  if (isPending || (desktop && paths.isPending)) return null;
  if (desktop && (!setup.hasFolders || (!skipMissing && paths.data?.unavailable.length))) {
    return <FirstRunSetupPage desktop={paths.data ?? { dataChosen: false, unavailable: [] }}
      onSkip={() => setSkipMissing(true)} />;
  }
  if (!setup?.hasFolders || setup.dataFolderChosen === false) return <FirstRunSetupPage />;
  return (
    <NavigationProvider initial={INITIAL_ROUTE}>
      <ResumeFlowProvider>
        <ShellLayout mobile={mobile} android={setup.android === true} />
        <BiosRequiredDialog />
      </ResumeFlowProvider>
    </NavigationProvider>
  );
}

function ShellLayout({ mobile, android }: { mobile: boolean; android: boolean }) {
  const { route, navigate, scrollRef, library, updateLibrary } = useNavigation();
  const { data: summary } = useLibrarySummary();
  const { data: systems = [] } = useLibrarySystems();
  const openSystem = (system: string) => {
    updateLibrary({ system, scrollOffset: 0 });
    navigate({ page: "library" });
  };
  // Sidebar "Library" means the whole library: drop system/search/filter/genre and
  // start at the top; sort is a preference and stays.
  const openPage = (page: RootPage) => {
    if (page === "library") {
      updateLibrary({ ...DEFAULT_LIBRARY_VIEW, sort: library.sort });
      scrollRef.current?.scrollTo({ top: 0 }); // already on Library: the grid stays mounted
    }
    navigate({ page });
  };
  useBackNavigationKeys();
  useAndroidBack(android);

  // New page starts at the top; the Library restores its own offset.
  useLayoutEffect(() => {
    if (route.page !== "library" && scrollRef.current) scrollRef.current.scrollTop = 0;
  }, [route, scrollRef]);

  return (
    <div className="flex h-full flex-col-reverse md:flex-row tablet:flex-row">
      <SidebarNavigation
        currentPage={rootPageOf(route)}
        onNavigate={openPage}
        gameCount={summary?.total}
        systems={systems.length > 1 ? systems : []}
        activeSystem={library.system}
        onOpenSystem={openSystem}
      />
      <main ref={scrollRef} className="relative min-h-0 min-w-0 flex-1 overflow-y-auto px-4 pt-5 pb-8 md:px-10 md:pt-8 md:pb-14 phone:px-f21 phone:pt-f21 phone:pb-f34 tablet:px-8 tablet:pt-8 tablet:pb-10">
        <ReconnectFoldersBanner />
        <PendingSavesBanner />
        {!mobile && <UpdateAvailableBanner />}
        <RoutedPage route={route} />
      </main>
      <LaunchingOverlay />
      <GameReadOverlay />
      {!mobile && capabilities.netplay && <NetplayLobbyHost />}
      <WebPlayerControls />
      <ScanProblemsHost />
    </div>
  );
}

function RoutedPage({ route }: { route: Route }) {
  switch (route.page) {
    case "home":
      return <HomePage />;
    case "library":
      return <LibraryPage focusSearch={route.focusSearch} />;
    case "detail":
      return <GameDetailPage key={route.gameId} gameId={route.gameId} />;
    case "whats-new":
      return <WhatsNewPage entryId={route.entryId} />;
    case "settings":
      return <SettingsPage />;
  }
}
