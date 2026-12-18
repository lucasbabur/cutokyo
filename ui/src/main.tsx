import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App.js";
import { initializeAppearance, loadAppearance } from "./appearance.js";
import { CommandProvider } from "./commands/context.js";
import { createTauriCommandClient } from "./commands/tauri.js";
import { AnnouncementProvider } from "./components/Announcer.js";
import { BootScreen } from "./components/BootScreen.js";
import { UnlockScreen, VaultGate } from "./components/VaultGate.js";
import { trackInputModality } from "./inputModality.js";
import type { CommandClient } from "./contracts.js";
import "./styles.css";

async function resolveCommandClient(): Promise<CommandClient> {
  if (import.meta.env.MODE === "native-e2e") {
    const { installNativeE2eBridge } =
      await import("./testing/nativeE2eBridge.js");
    await installNativeE2eBridge();
  }

  if (
    import.meta.env.DEV &&
    import.meta.env.VITE_CUTOKYO_BROWSER_FIXTURES === "1"
  ) {
    const { createBrowserFixtureClient } =
      await import("./fixtures/browserAdapter.js");
    const selector = new URLSearchParams(globalThis.location.search).get(
      "jev_case",
    );
    const client = createBrowserFixtureClient(selector);
    Object.defineProperty(globalThis, "__CUTOKYO_FIXTURE_AUDIT__", {
      configurable: true,
      value: () => client.fixtureAudit(),
    });
    return client;
  }
  return createTauriCommandClient();
}

// Apply the OS appearance synchronously; the saved choice is read before the
// first app render when the command responds promptly.
initializeAppearance();
trackInputModality(document.documentElement);
const container = document.querySelector<HTMLDivElement>("#root");
if (container === null) throw new Error("Cutokyo root element is missing.");

const root = createRoot(container);
// A quick open skips the boot screen: the saved theme is unknown until history is open.
const bootScreen = setTimeout(() => root.render(<BootScreen />), 300);

void resolveCommandClient()
  .then(async (client) => {
    const historyOpened = client.waitForHistory();
    if ((await client.getEncryptionStatus()).state === "locked") {
      clearTimeout(bootScreen);
      await new Promise<void>((resolve) => {
        // A terminal may unlock history too; it then opens without this screen.
        void historyOpened.catch(() => undefined).then(resolve);
        root.render(
          <CommandProvider client={client}>
            <UnlockScreen onUnlocked={resolve} />
          </CommandProvider>,
        );
      });
      root.render(<BootScreen />);
    }
    await historyOpened;
    clearTimeout(bootScreen);
    await loadAppearance(client);
    root.render(
      <StrictMode>
        <CommandProvider client={client}>
          <AnnouncementProvider>
            <VaultGate>
              <App />
            </VaultGate>
          </AnnouncementProvider>
        </CommandProvider>
      </StrictMode>,
    );
  })
  .catch((reason: unknown) => {
    const message = reason instanceof Error ? reason.message : String(reason);
    clearTimeout(bootScreen);
    root.unmount();
    const alert = document.createElement("div");
    alert.className = "fatal-startup";
    alert.setAttribute("role", "alert");
    alert.textContent = `Cutokyo could not initialize its application command boundary: ${message}`;
    container.append(alert);
  });
