
import {
  motion,
  useReducedMotion,
} from "motion/react";

import {
  Check,
  Copy,
  RefreshCw,
  X,
} from "lucide-react";

import {
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";

import type {
  KeyboardEvent,
} from "react";

import { bridge } from "../services/audioBridge";

/**
 * Settings → About → Third-party notices.
 *
 * IDs map to fixed, allowlisted backend resources.
 * Legal text is loaded from the resources distributed
 * with the installed application.
 *
 * Sidebar content is intentionally concise.
 * Full legal information belongs in the document viewer.
 */

const ITEMS = [
  {
    id: "steam-audio",
    title: "Steam Audio",
    description: "Valve Corporation · Apache 2.0",
  },
  {
    id: "steam-audio-third-party",
    title: "Steam Audio components",
    description: "Third-party software licences",
  },
  {
    id: "hrtf-data",
    title: "HRTF measurement data",
    description: "MIT KEMAR · CIPIC",
  },
  {
    id: "all",
    title: "Open-source dependencies",
    description: "Dependency licences and notices",
  },
  {
    id: "product",
    title: "Vyomdhvani",
    description: "Product and artwork attribution",
  },
] as const;

type Id = (typeof ITEMS)[number]["id"];

type LoadState =
  | "loading"
  | "ready"
  | "error";

type CopyState =
  | "idle"
  | "copied"
  | "error";

const LOAD_ERROR =
  "This notice could not be loaded. Please try again. If the problem persists, restart Vyomdhvani.";

const COPY_ERROR =
  "Could not copy the notice. Clipboard access may be unavailable.";

const BROWSER_PREVIEW_MESSAGE =
  "The complete licence documents are available in the installed desktop application. This browser preview does not include the packaged legal documents.";

const FOCUSABLE_SELECTOR = [
  "button:not([disabled])",
  "textarea:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "a[href]",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

export function ThirdPartyNotices({
  onClose,
}: {
  onClose: () => void;
}) {
  const [id, setId] = useState<Id>("steam-audio");

  const [text, setText] = useState("");

  const [state, setState] =
    useState<LoadState>("loading");

  const [copyState, setCopyState] =
    useState<CopyState>("idle");

  const [retryCount, setRetryCount] =
    useState(0);

  const box = useRef<HTMLDivElement>(null);

  const shouldReduceMotion = useReducedMotion();

  const selectedItem = ITEMS.find(
    (item) => item.id === id,
  );

  /**
   * Detect the backend's browser-only preview response.
   * It must never be presented as actual legal text.
   */
  const isBrowserPreview =
    state === "ready" &&
    text.trimStart().startsWith("Browser preview:");

  /**
   * Load the selected notice.
   *
   * Stale requests cannot update component state.
   */
  useEffect(() => {
    let live = true;

    setState("loading");
    setText("");
    setCopyState("idle");

    bridge.thirdPartyNotice(id).then(
      (notice) => {
        if (!live) return;

        setText(notice);
        setState("ready");
      },
      () => {
        if (!live) return;

        setText("");
        setState("error");
      },
    );

    return () => {
      live = false;
    };
  }, [id, retryCount]);

  /**
   * Initial focus and focus restoration.
   */
  useEffect(() => {
    const previousFocus =
      document.activeElement as HTMLElement | null;

    const initialFocus =
      box.current?.querySelector<HTMLElement>(
        "[data-initial-focus]",
      );

    initialFocus?.focus();

    return () => {
      if (previousFocus?.isConnected) {
        previousFocus.focus();
      }
    };
  }, []);

  /**
   * Keyboard interaction:
   * - Escape closes the dialog.
   * - Tab and Shift+Tab stay inside the dialog.
   */
  const handleKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
        return;
      }

      if (event.key !== "Tab") return;

      const dialog = box.current;

      if (!dialog) return;

      const focusable = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          FOCUSABLE_SELECTOR,
        ),
      ).filter(
        (element) =>
          !element.hasAttribute("disabled") &&
          element.getAttribute("aria-hidden") !== "true" &&
          element.getClientRects().length > 0,
      );

      if (focusable.length === 0) {
        event.preventDefault();
        dialog.focus();
        return;
      }

      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const active = document.activeElement;

      if (!dialog.contains(active)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
        return;
      }

      if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    },
    [onClose],
  );

  /**
   * Select a notice category.
   */
  const selectNotice = useCallback(
    (nextId: Id) => {
      if (nextId === id) return;

      setId(nextId);
    },
    [id],
  );

  /**
   * Retry loading the selected notice.
   */
  const retry = useCallback(() => {
    setRetryCount((count) => count + 1);
  }, []);

  /**
   * Copy the complete original legal notice.
   *
   * Browser preview messages are deliberately excluded.
   */
  const copyNotice = useCallback(async () => {
    if (
      state !== "ready" ||
      !text ||
      isBrowserPreview
    ) {
      return;
    }

    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("Clipboard API unavailable");
      }

      await navigator.clipboard.writeText(text);

      setCopyState("copied");
    } catch {
      setCopyState("error");
    }
  }, [
    state,
    text,
    isBrowserPreview,
  ]);

  /**
   * Reset copy feedback.
   */
  useEffect(() => {
    if (copyState === "idle") return;

    const timeout = window.setTimeout(() => {
      setCopyState("idle");
    }, 2500);

    return () => {
      window.clearTimeout(timeout);
    };
  }, [copyState]);

  return (
    <motion.div
      className="fixed inset-0 z-[300] grid place-items-center bg-ink/80 p-3 backdrop-blur-sm sm:p-4"
      initial={
        shouldReduceMotion
          ? false
          : { opacity: 0 }
      }
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.16 }}
      onClick={onClose}
    >
      <motion.div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby="third-party-notices-title"
        aria-describedby="third-party-notices-description"
        aria-busy={state === "loading"}
        tabIndex={-1}
        className="panel relative flex h-[min(720px,calc(100dvh-1.5rem))] w-[min(1040px,calc(100vw-1.5rem))] flex-col overflow-hidden p-4 sm:p-6"
        initial={
          shouldReduceMotion
            ? false
            : {
                y: 16,
                opacity: 0,
              }
        }
        animate={{
          y: 0,
          opacity: 1,
        }}
        exit={
          shouldReduceMotion
            ? { opacity: 0 }
            : {
                y: 8,
                opacity: 0,
              }
        }
        transition={{
          type: "spring",
          stiffness: 420,
          damping: 34,
        }}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        {/* Header */}
        <div className="relative flex shrink-0 items-start justify-between gap-4 pr-9">
          <div className="min-w-0">
            <h2
              id="third-party-notices-title"
              className="display m-0 text-[27px] text-bone sm:text-[34px]"
            >
              Third-party{" "}
              <em className="display-i text-signal">
                notices
              </em>
            </h2>

            <p
              id="third-party-notices-description"
              className="label mt-1 mb-4"
            >
              Software and data distributed with Vyomdhvani
            </p>
          </div>

          <button
            type="button"
            aria-label="Close third-party notices"
            onClick={onClose}
            className="btn btn-ghost absolute top-0 right-0 flex h-8 w-8 shrink-0 items-center justify-center p-0"
          >
            <X size={15} />
          </button>
        </div>

        {/* Main content */}
        <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 sm:grid-cols-[230px_minmax(0,1fr)] sm:gap-4">

          {/* Notice categories */}
          <nav
            aria-label="Notice categories"
            className="flex min-h-0 min-w-0 flex-col"
          >
            <ul className="m-0 flex max-h-[116px] min-h-0 list-none flex-row gap-2 overflow-x-auto overflow-y-hidden p-0 sm:max-h-none sm:flex-1 sm:flex-col sm:overflow-x-hidden sm:overflow-y-auto">
              {ITEMS.map((item) => {
                const selected = id === item.id;

                return (
                  <li
                    key={item.id}
                    className="w-[190px] shrink-0 sm:w-full"
                  >
                    <button
                      type="button"
                      data-initial-focus={
                        selected ? "" : undefined
                      }
                      aria-pressed={selected}
                      onClick={() =>
                        selectNotice(item.id)
                      }
                      className={[
                        "flex min-h-[68px] w-full flex-col justify-center rounded-[6px] border px-3 py-2.5 text-left transition-colors",
                        "focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-signal",
                        selected
                          ? "border-signal bg-signal/10"
                          : "border-rule hover:border-bone-dim",
                      ].join(" ")}
                    >
                      <span className="block text-[12.5px] font-semibold leading-[1.4] text-bone sm:text-[13px]">
                        {item.title}
                      </span>

                      <span className="label mt-1 block text-[10px] leading-[1.5] normal-case tracking-[0.01em] sm:text-[10.5px]">
                        {item.description}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </nav>

          {/* Document viewer */}
          <section
            aria-label={`${selectedItem?.title ?? "Selected"} notice`}
            className="lcd flex min-h-0 min-w-0 flex-col overflow-hidden"
          >
            {/* Document toolbar */}
            <div className="flex min-h-[44px] shrink-0 items-center justify-between gap-3 border-b border-rule px-3 py-2">
              <span className="label min-w-0 truncate normal-case tracking-[0.02em]">
                {selectedItem?.title ?? "Notice"}
              </span>

              {state === "ready" && !isBrowserPreview && (
                <button
                  type="button"
                  onClick={copyNotice}
                  className="btn btn-ghost flex shrink-0 items-center gap-1.5 px-2 py-1 text-[11px]"
                  aria-label="Copy complete notice text"
                >
                  {copyState === "copied" ? (
                    <>
                      <Check size={13} />
                      Copied
                    </>
                  ) : copyState === "error" ? (
                    <>
                      <Copy size={13} />
                      Try again
                    </>
                  ) : (
                    <>
                      <Copy size={13} />
                      Copy
                    </>
                  )}
                </button>
              )}

              {state === "error" && (
                <button
                  type="button"
                  onClick={retry}
                  className="btn btn-ghost flex shrink-0 items-center gap-1.5 px-2 py-1 text-[11px]"
                >
                  <RefreshCw size={13} />
                  Retry
                </button>
              )}
            </div>

            {/* Loading state */}
            {state === "loading" && (
              <div
                className="flex min-h-0 flex-1 items-center justify-center gap-2 text-[12px] text-bone-dim"
                role="status"
                aria-live="polite"
              >
                <RefreshCw
                  size={14}
                  className={
                    shouldReduceMotion
                      ? ""
                      : "animate-spin"
                  }
                />

                Loading notice…
              </div>
            )}

            {/* Browser preview */}
            {state === "ready" && isBrowserPreview && (
              <div className="flex min-h-0 flex-1 items-center justify-center p-6 sm:p-10">
                <div className="flex max-w-md flex-col items-center gap-4 text-center">
                  <div className="flex h-11 w-11 items-center justify-center rounded-full border border-rule bg-panel-2">
                    <Copy
                      size={17}
                      className="text-bone-dim"
                    />
                  </div>

                  <div>
                    <p className="display m-0 text-[19px] text-bone">
                      Licence documents
                    </p>

                    <p className="mt-2 mb-0 text-[11.5px] leading-[1.8] text-bone-dim">
                      {BROWSER_PREVIEW_MESSAGE}
                    </p>
                  </div>
                </div>
              </div>
            )}

            {/* Actual legal document */}
            {state === "ready" && !isBrowserPreview && (
              <textarea
                readOnly
                aria-label={`${selectedItem?.title ?? "Selected"} notice text`}
                spellCheck={false}
                className="field h-auto min-h-0 w-full flex-1 resize-none overflow-auto rounded-none border-0 bg-transparent px-4 py-4 font-mono text-[11.5px] leading-[1.8] text-bone-dim focus:border-0 focus:outline-none sm:px-5 sm:py-5 sm:text-[12px]"
                style={{ userSelect: "text" }}
                value={text}
              />
            )}

            {/* Error state */}
            {state === "error" && (
              <div
                className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 p-6 text-center"
                role="alert"
              >
                <p className="m-0 max-w-sm text-[12px] leading-[1.7] text-bone-dim">
                  {LOAD_ERROR}
                </p>

                <button
                  type="button"
                  onClick={retry}
                  className="btn btn-ghost flex items-center gap-2"
                >
                  <RefreshCw size={13} />
                  Try again
                </button>
              </div>
            )}

            {/* Visible copy failure */}
            {copyState === "error" && state === "ready" && !isBrowserPreview && (
              <div
                className="shrink-0 border-t border-rule px-3 py-2 text-[10px] text-amber"
                role="status"
                aria-live="polite"
              >
                {COPY_ERROR}
              </div>
            )}

            {/* Screen-reader copy feedback */}
            <div
              className="sr-only"
              role="status"
              aria-live="polite"
            >
              {copyState === "copied"
                ? "Notice copied to clipboard."
                : copyState === "error"
                  ? COPY_ERROR
                  : ""}
            </div>
          </section>
        </div>

        {/* Footer */}
        <div className="mt-3 flex shrink-0 flex-col gap-2 border-t border-rule pt-3">
          <p className="label m-0 max-w-3xl normal-case leading-[1.65] tracking-[0.02em]">
            Vyomdhvani is an independent product developed by
            {" "}Deadserpent Studios. It is not affiliated with,
            sponsored by, or endorsed by Valve Corporation.
          </p>
        </div>
      </motion.div>
    </motion.div>
  );
}
