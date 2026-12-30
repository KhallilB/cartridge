import { Button, Input, Select } from "@kb.ui/react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import type { AgentAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type { AgentConfigureInput, AgentStatus, LocalModel, ProviderKind } from "../ipc/types";
import { SlimAlert } from "../ui/SlimAlert";
import { ModelBox } from "./ModelBox";
import "./chat.css";

const PROVIDER_OPTIONS: readonly { value: ProviderKind; label: string }[] = [
  { value: "anthropic", label: "Anthropic" },
  { value: "open_ai", label: "OpenAI" },
  { value: "gemini", label: "Gemini" },
  { value: "open_ai_compatible", label: "OpenAI-Compatible (Local)" },
];

const isProviderKind = (v: string | null): v is ProviderKind =>
  PROVIDER_OPTIONS.some((o) => o.value === v);

const LOOPBACK = new Set(["127.0.0.1", "localhost", "[::1]", "::1"]);

function isOnThisComputer(address: string): boolean {
  try {
    return LOOPBACK.has(new URL(address).hostname);
  } catch {
    return false;
  }
}

function validateBaseUrl(provider: ProviderKind, raw: string): string | null {
  const value = raw.trim();
  if (!value) {
    return provider === "open_ai_compatible"
      ? "Endpoint URL is required for OpenAI-Compatible providers."
      : null;
  }
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return "Endpoint URL is not valid.";
  }
  if (parsed.username || parsed.password) return "Endpoint URL must not contain credentials.";
  const loopback = LOOPBACK.has(parsed.hostname);
  if (!(parsed.protocol === "https:" || (parsed.protocol === "http:" && loopback))) {
    return "Endpoint URL must use https (or http only for localhost/127.0.0.1).";
  }
  return null;
}

export interface AgentOnboardingProps {
  readonly agent: AgentAccess;
  readonly initialStatus?: AgentStatus | null;
  readonly onConfigured: (status: AgentStatus) => void;
  readonly onBusyChange?: (busy: boolean) => void;
}

/** Provider setup on matte stone; API keys stay out of React state and browser storage. */
export function AgentOnboarding({
  agent,
  initialStatus,
  onConfigured,
  onBusyChange,
}: AgentOnboardingProps) {
  const [provider, setProvider] = useState<ProviderKind>(initialStatus?.provider ?? "anthropic");
  const [model, setModel] = useState(initialStatus?.model ?? "");
  const [baseUrl, setBaseUrl] = useState(initialStatus?.base_url ?? "");
  const [busy, setBusy] = useState<"idle" | "saving" | "testing" | "searching">("idle");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [localModels, setLocalModels] = useState<readonly LocalModel[] | null>(null);
  /** Counts changes of provider, key and address, to drop a model list read before one. */
  const [source, setSource] = useState(0);
  /** Whether the key box holds anything. The key itself stays out of state. */
  const [hasTypedKey, setHasTypedKey] = useState(false);
  const apiKeyRef = useRef<HTMLInputElement | null>(null);
  const providerRef = useRef(provider);
  const searchSeqRef = useRef(0);
  const editsRef = useRef(0);
  /** Settles when the last save has ended, well or not. */
  const savingRef = useRef<Promise<unknown>>(Promise.resolve());
  providerRef.current = provider;

  useEffect(() => {
    onBusyChange?.(busy !== "idle");
    return () => onBusyChange?.(false);
  }, [busy, onBusyChange]);

  useEffect(() => {
    return () => {
      searchSeqRef.current += 1;
    };
  }, []);

  const clearSecretInput = () => {
    if (apiKeyRef.current) apiKeyRef.current.value = "";
    setHasTypedKey(false);
  };

  const noteEdit = () => {
    editsRef.current += 1;
    setSaved(false);
  };

  const forgetList = () => setSource((count) => count + 1);

  // Entering the model box must never send a typed key to a typed address.
  const address = baseUrl.trim();
  const isSaved =
    !hasTypedKey &&
    initialStatus?.configured === true &&
    initialStatus.provider === provider &&
    // As the desktop stores it, with no slash at the end.
    (initialStatus.base_url ?? "") === address.replace(/\/+$/, "");
  const isDefault = !address && provider !== "open_ai_compatible";
  const readsOnEntry = isDefault || isSaved || isOnThisComputer(address);

  /** Rejects with the words to show under the model box. */
  const listModels = async () => {
    const urlError = validateBaseUrl(provider, baseUrl);
    if (urlError) throw urlError;
    const key = apiKeyRef.current?.value.trim() || null;
    try {
      // A key being saved isn't in the keychain yet.
      await savingRef.current;
      const base_url = baseUrl.trim() || null;
      return await agent.listModels({ provider, model, base_url, api_key: key });
    } catch (err) {
      const { code, message } = parseErrorPayload(err);
      // Refused before anything was sent: there is no typed key, and none saved for this address.
      const needsKey = code === "INVALID_PARAMS" && !key && provider !== "open_ai_compatible";
      throw needsKey ? "Enter an API key to list models." : `Couldn't list models. ${message}`;
    }
  };

  const readForm = (): AgentConfigureInput | null => {
    setError(null);
    setNotice(null);
    setSaved(false);

    const trimmedModel = model.trim();
    if (!trimmedModel) {
      setError("Model name is required.");
      return null;
    }
    const urlError = validateBaseUrl(provider, baseUrl);
    if (urlError) {
      setError(urlError);
      return null;
    }
    return {
      provider,
      model: trimmedModel,
      base_url: baseUrl.trim() || null,
      api_key: apiKeyRef.current?.value.trim() || null,
    };
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy !== "idle") return;
    setBusy("saving");
    try {
      const input = readForm();
      if (!input) return;
      clearSecretInput();
      const edits = editsRef.current;
      const save = agent.configure(input);
      savingRef.current = save.catch(() => {});
      onConfigured(await save);
      // An edit made meanwhile isn't saved.
      setSaved(editsRef.current === edits);
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setBusy("idle");
    }
  };

  const handleTest = async () => {
    if (busy !== "idle") return;
    setBusy("testing");
    try {
      const input = readForm();
      if (!input) return;
      const res = await agent.testConnection(input);
      setNotice(
        res.ok
          ? `Connected to ${res.provider} (${res.model}). Press Connect to save these settings.`
          : `${res.model} isn't ready.`,
      );
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setBusy("idle");
    }
  };

  const handleFindLocal = async () => {
    if (busy !== "idle") return;
    const seq = ++searchSeqRef.current;
    setBusy("searching");
    setError(null);
    setNotice(null);
    setLocalModels(null);
    try {
      const found = await agent.findLocalModels();
      if (seq !== searchSeqRef.current || providerRef.current !== "open_ai_compatible") return;
      setLocalModels(found);
    } catch (err) {
      if (seq !== searchSeqRef.current) return;
      setError(parseErrorPayload(err).message);
    } finally {
      if (seq === searchSeqRef.current) setBusy("idle");
    }
  };

  const applyLocalModel = (found: LocalModel) => {
    // A key typed for another endpoint must not go to this one.
    if (found.baseUrl !== baseUrl.trim()) {
      clearSecretInput();
      forgetList();
    }
    noteEdit();
    setModel(found.model);
    setBaseUrl(found.baseUrl);
    setNotice(null);
  };

  return (
    <section className="crt-agent-onboarding" aria-labelledby="agent-onboarding-title">
      <h2 id="agent-onboarding-title" className="crt-agent-onboarding-title crt-voice-names">
        Set up an agent
      </h2>
      <p className="wb-palette-meta crt-voice-reads">
        Keys are saved in the OS keychain and never stored in browser storage.
      </p>
      {error && (
        <SlimAlert tone="danger" title="Not connected.">
          {error}
        </SlimAlert>
      )}
      {notice && (
        <SlimAlert tone="success" title="Connection works.">
          {notice}
        </SlimAlert>
      )}
      <form
        className="crt-agent-onboarding-form"
        onSubmit={(e) => void handleSubmit(e)}
        onChange={noteEdit}
      >
        <Select
          label="Provider"
          value={provider}
          options={PROVIDER_OPTIONS.map((o) => ({ value: o.value, label: o.label }))}
          onValueChange={(next) => {
            if (!isProviderKind(next) || next === provider) return;
            setProvider(next);
            noteEdit();
            searchSeqRef.current += 1;
            setLocalModels(null);
            setBusy((prev) => (prev === "searching" ? "idle" : prev));
            setNotice(null);
            // The old endpoint would otherwise receive the new provider's key, and vice versa.
            setBaseUrl("");
            clearSecretInput();
            forgetList();
          }}
        />
        {provider === "open_ai_compatible" && (
          <div className="crt-local-models">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              loading={busy === "searching"}
              disabled={busy === "saving" || busy === "testing"}
              onClick={() => void handleFindLocal()}
            >
              Find local models
            </Button>
            <output>
              {localModels?.length === 0 &&
                "No local models found. Start Ollama or LM Studio, then try again."}
            </output>
            {localModels !== null && localModels.length > 0 && (
              <ul aria-label="Local models">
                {localModels.map((found) => (
                  <li key={`${found.baseUrl} ${found.model}`}>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      aria-label={`Use ${found.model} from ${found.server}`}
                      onClick={() => applyLocalModel(found)}
                    >
                      {found.model} · {found.server}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
        <Input
          label="Endpoint URL (optional)"
          size="sm"
          value={baseUrl}
          onChange={(e) => {
            setBaseUrl(e.target.value);
            setNotice(null);
            forgetList();
          }}
          placeholder={
            provider === "open_ai_compatible" ? "http://127.0.0.1:11434/v1" : "Default endpoint"
          }
        />
        <Input
          ref={apiKeyRef}
          label="API key"
          type="password"
          size="sm"
          autoComplete="off"
          onChange={(e) => {
            setHasTypedKey(Boolean(e.target.value.trim()));
            setNotice(null);
            forgetList();
          }}
          placeholder={
            initialStatus?.has_key ? "Saved in keychain (leave blank to keep)" : "sk-..."
          }
        />
        <ModelBox
          value={model}
          source={source}
          readsOnEntry={readsOnEntry}
          load={listModels}
          placeholder={provider === "anthropic" ? "claude-sonnet-4-20250514" : "gpt-4.1"}
          onChange={(next) => {
            setModel(next);
            setNotice(null);
            // A pick from the list raises no change event on the form.
            noteEdit();
          }}
        />
        <div className="crt-agent-actions">
          <Button type="submit" variant="primary" size="sm" loading={busy === "saving"}>
            Connect
          </Button>
          <Button
            type="button"
            variant="secondary"
            size="sm"
            loading={busy === "testing"}
            disabled={busy === "saving"}
            onClick={() => void handleTest()}
          >
            Test connection
          </Button>
          <output>{saved && "Saved"}</output>
        </div>
      </form>
    </section>
  );
}
