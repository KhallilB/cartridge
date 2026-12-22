import { Button, Input, Select } from "@kb.ui/react";
import { type FormEvent, useCallback, useEffect, useRef, useState } from "react";
import type { AgentAccess } from "../ipc/client";
import { parseErrorPayload } from "../ipc/contracts";
import type {
  AgentConfigureInput,
  AgentStatus,
  LocalModelOption,
  ProviderKind,
} from "../ipc/types";
import { SlimAlert } from "../ui/SlimAlert";
import "./chat.css";

const PROVIDER_OPTIONS: readonly { value: ProviderKind; label: string }[] = [
  { value: "anthropic", label: "Anthropic" },
  { value: "open_ai", label: "OpenAI" },
  { value: "gemini", label: "Gemini" },
  { value: "open_ai_compatible", label: "OpenAI-Compatible (Local)" },
];

const isProviderKind = (v: string | null): v is ProviderKind =>
  PROVIDER_OPTIONS.some((o) => o.value === v);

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
  const host = parsed.hostname;
  const loopback =
    host === "127.0.0.1" || host === "localhost" || host === "[::1]" || host === "::1";
  if (!(parsed.protocol === "https:" || (parsed.protocol === "http:" && loopback))) {
    return "Endpoint URL must use https (or http only for localhost/127.0.0.1).";
  }
  return null;
}

export interface AgentOnboardingProps {
  readonly agent: AgentAccess;
  readonly initialStatus?: AgentStatus | null;
  readonly onConfigured: (status: AgentStatus) => void;
  readonly onSkip: () => void;
  readonly onBusyChange?: (busy: boolean) => void;
}

/** Provider setup on matte stone; API keys stay out of React state and browser storage. */
export function AgentOnboarding({
  agent,
  initialStatus,
  onConfigured,
  onSkip,
  onBusyChange,
}: AgentOnboardingProps) {
  const [provider, setProvider] = useState<ProviderKind>(initialStatus?.provider ?? "anthropic");
  const [model, setModel] = useState(initialStatus?.model ?? "");
  const [baseUrl, setBaseUrl] = useState(initialStatus?.base_url ?? "");
  const [localModels, setLocalModels] = useState<readonly LocalModelOption[]>([]);
  const [scanningLocal, setScanningLocal] = useState(false);
  const [busy, setBusy] = useState<"idle" | "saving" | "testing">("idle");
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const apiKeyRef = useRef<HTMLInputElement | null>(null);

  const modelRef = useRef(model);
  const baseUrlRef = useRef(baseUrl);
  const providerRef = useRef(provider);
  const scanSeqRef = useRef(0);
  modelRef.current = model;
  baseUrlRef.current = baseUrl;
  providerRef.current = provider;

  const scanLocal = useCallback(async () => {
    if (!agent.discoverLocal) return;
    const seq = ++scanSeqRef.current;
    setScanningLocal(true);
    try {
      const found = await agent.discoverLocal();
      if (seq !== scanSeqRef.current || providerRef.current !== "open_ai_compatible") return;
      setLocalModels(found);
      const first = found[0];
      if (first && !modelRef.current.trim() && !baseUrlRef.current.trim()) {
        setModel(first.model);
        setBaseUrl(first.baseUrl);
      }
    } catch {
      if (seq !== scanSeqRef.current) return;
      setLocalModels([]);
    } finally {
      if (seq === scanSeqRef.current) setScanningLocal(false);
    }
  }, [agent]);

  useEffect(() => {
    if (provider === "open_ai_compatible") {
      void scanLocal();
    }
    return () => {
      scanSeqRef.current += 1;
    };
  }, [provider, scanLocal]);

  useEffect(() => {
    onBusyChange?.(busy !== "idle");
    return () => onBusyChange?.(false);
  }, [busy, onBusyChange]);

  const clearSecretInput = () => {
    if (apiKeyRef.current) apiKeyRef.current.value = "";
  };

  const readForm = (): AgentConfigureInput | null => {
    setError(null);
    setNotice(null);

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
      onConfigured(await agent.configure(input));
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
          : `Connection check returned not ready for ${res.model}.`,
      );
    } catch (err) {
      setError(parseErrorPayload(err).message);
    } finally {
      setBusy("idle");
    }
  };

  return (
    <section className="crt-agent-onboarding" aria-labelledby="agent-onboarding-title">
      <h2 id="agent-onboarding-title" className="crt-agent-onboarding-title crt-voice-names">
        Connect an agent
      </h2>
      <p className="wb-palette-meta crt-voice-reads">
        Keys are saved in the OS keychain and never stored in browser storage.
      </p>
      {error && (
        <SlimAlert tone="danger" role="alert" title="Could not connect">
          {error}
        </SlimAlert>
      )}
      {notice && (
        <SlimAlert tone="success" title="Connection ready">
          {notice}
        </SlimAlert>
      )}
      <form className="crt-agent-onboarding-form" onSubmit={(e) => void handleSubmit(e)}>
        <Select
          label="Provider"
          value={provider}
          options={PROVIDER_OPTIONS.map((o) => ({ value: o.value, label: o.label }))}
          onValueChange={(next) => {
            if (!isProviderKind(next) || next === provider) return;
            setProvider(next);
            scanSeqRef.current += 1;
            setScanningLocal(false);
            setLocalModels([]);
            setNotice(null);
            // The old endpoint would otherwise receive the new provider's key, and vice versa.
            setBaseUrl("");
            clearSecretInput();
          }}
        />
        {provider === "open_ai_compatible" && agent.discoverLocal && (
          <div className="crt-agent-actions">
            {localModels.length > 0 && (
              <Select
                label="Detected model"
                value={`${baseUrl}::${model}`}
                options={localModels.map((opt) => ({
                  value: `${opt.baseUrl}::${opt.model}`,
                  label: `${opt.model} (${opt.runtime})`,
                }))}
                onValueChange={(next) => {
                  const chosen = localModels.find((opt) => `${opt.baseUrl}::${opt.model}` === next);
                  if (!chosen) return;
                  setModel(chosen.model);
                  setBaseUrl(chosen.baseUrl);
                  setNotice(null);
                }}
              />
            )}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              loading={scanningLocal}
              onClick={() => void scanLocal()}
            >
              Scan again
            </Button>
          </div>
        )}
        <Input
          label="Model"
          size="sm"
          value={model}
          onChange={(e) => {
            setModel(e.target.value);
            setNotice(null);
          }}
          placeholder={provider === "anthropic" ? "claude-sonnet-4-20250514" : "gpt-4.1"}
        />
        <Input
          label="Endpoint URL (optional)"
          size="sm"
          value={baseUrl}
          onChange={(e) => {
            setBaseUrl(e.target.value);
            setNotice(null);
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
          onChange={() => setNotice(null)}
          placeholder={
            initialStatus?.has_key ? "Saved in keychain (leave blank to keep)" : "sk-..."
          }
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
            Test Connection
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="crt-agent-actions-end"
            disabled={busy !== "idle"}
            onClick={onSkip}
          >
            Skip — use manually
          </Button>
        </div>
      </form>
    </section>
  );
}
