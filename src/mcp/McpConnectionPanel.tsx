import { Badge, Button, CodeBlock, CopyableText, Dialog, Popover, Status } from "@kb.ui/react";
import { useCallback, useEffect, useRef, useState } from "react";
import type { McpAccess } from "../ipc/client";
import {
  type CliAgentCheck,
  type McpClientStatus,
  type McpConnection,
  parseErrorPayload,
} from "../ipc/contracts";
import { SlimAlert } from "../ui/SlimAlert";
import "./mcp.css";

const TOKEN_MASK = "••••••••";

const isWindows = (path: string) => /^([a-z]:|\\)\\/i.test(path);

/** Escape PowerShell expansion and smart double-quote delimiters inside Windows paths. */
const quote = (path: string) =>
  isWindows(path) ? `"${path.replace(/[$`“”]/g, "`$&")}"` : `'${path.replaceAll("'", "'\\''")}'`;

/** Claude Code and Codex go through the shim, which reads the token itself. */
function stdioCommands({ shimPath, manifestPath }: McpConnection) {
  const shim = shimPath === null ? "mcp-stdio-shim" : quote(shimPath);
  // PowerShell drops a bare -- when the client is an npm .ps1 wrapper.
  const end = isWindows(manifestPath) ? '"--"' : "--";
  const server = `cartridge ${end} ${shim} --manifest ${quote(manifestPath)}`;
  return {
    claude: `claude mcp add --scope user ${server}`,
    codex: `codex mcp add ${server}`,
  };
}

const agyCommand = ({ url }: McpConnection, token: string) =>
  `agy mcp add --header "Authorization: Bearer ${token}" cartridge ${url}`;

function healthBadge(check: CliAgentCheck): {
  tone: "success" | "warning" | "danger" | "neutral";
  label: string;
} {
  switch (check.status) {
    case "ready":
      return { tone: "success", label: check.version ? `Ready · ${check.version}` : "Ready" };
    case "needs_mcp":
      return { tone: "warning", label: "Needs setup" };
    case "permission_denied":
      return { tone: "danger", label: "Permission blocked" };
    case "not_executable":
      return { tone: "danger", label: "Can't run" };
    case "not_installed":
      return { tone: "neutral", label: "Not installed" };
  }
}

export interface McpConnectionPanelProps {
  readonly access: McpAccess;
}

export function McpConnectionPanel({ access }: McpConnectionPanelProps) {
  return (
    <Popover>
      <Popover.Trigger render={<Button variant="ghost" size="sm" />}>Connect MCP…</Popover.Trigger>
      <Popover.Content
        title="Connect an MCP client"
        description="Connect a local coding agent directly or copy its setup command."
        align="end"
        data-theme="dark"
        className="mcp-popover crt-voice-reads"
      >
        <Popover.Body>
          <ConnectionDetails access={access} />
        </Popover.Body>
        <Popover.Footer>
          <Popover.Close render={<Button variant="ghost" size="sm" />}>Close</Popover.Close>
        </Popover.Footer>
      </Popover.Content>
    </Popover>
  );
}

export interface McpConnectionDialogProps extends McpConnectionPanelProps {
  readonly open: boolean;
  readonly onClose: () => void;
}

/** Controlled dialog variant for launching Connect MCP from the Project menu. */
export function McpConnectionDialog({ access, open, onClose }: McpConnectionDialogProps) {
  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <Dialog.Content
        title="Connect an MCP client"
        description="Connect a local coding agent directly or copy its setup command."
        data-theme="dark"
        className="mcp-popover crt-voice-reads"
      >
        <Dialog.Body>{open ? <ConnectionDetails access={access} /> : null}</Dialog.Body>
        <Dialog.Actions>
          <Dialog.Close render={<Button variant="ghost" size="sm" />}>Close</Dialog.Close>
        </Dialog.Actions>
      </Dialog.Content>
    </Dialog>
  );
}

/** Mounted only while the popover/dialog is open, so closing it forgets a shown token. */
function ConnectionDetails({ access }: McpConnectionPanelProps) {
  const [connection, setConnection] = useState<McpConnection | null>(null);
  const [clients, setClients] = useState<readonly McpClientStatus[]>([]);
  const [checks, setChecks] = useState<readonly CliAgentCheck[]>([]);
  const [checking, setChecking] = useState(false);
  const [confirmId, setConfirmId] = useState<string | null>(null);
  const [writingId, setWritingId] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  const [error, setError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const loadProbes = useCallback(async () => {
    setChecking(true);
    try {
      const [nextClients, nextChecks] = await Promise.all([
        access.detectClients?.().catch(() => []) ?? Promise.resolve([]),
        access.checkCliAgents?.().catch(() => []) ?? Promise.resolve([]),
      ]);
      setClients(nextClients);
      setChecks(nextChecks);
    } finally {
      setChecking(false);
    }
  }, [access]);

  useEffect(() => {
    let active = true;
    access
      .connection()
      .then((value) => {
        if (active) setConnection(value);
      })
      .catch((err) => {
        if (active) setError(parseErrorPayload(err).message);
      });
    void loadProbes();
    return () => {
      active = false;
    };
  }, [access, loadProbes]);

  const toggleDetails = (id: string) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleRegister = async (client: McpClientStatus) => {
    if (!access.registerClient) return;
    setActionError(null);
    setNotice(null);
    setWritingId(client.id);
    try {
      const updated = await access.registerClient(client.id);
      setClients((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
      setConfirmId(null);
      setNotice(`Connected ${updated.label}. Restart it to pick up Cartridge.`);
      void loadProbes();
    } catch (err) {
      setActionError(parseErrorPayload(err).message);
    } finally {
      setWritingId(null);
    }
  };

  if (error) return <Failure title="The MCP server can't be reached" message={error} />;
  if (!connection) return null;

  const stdio = stdioCommands(connection);
  const clientById = new Map(clients.map((c) => [c.id, c]));
  const checkById = new Map(checks.map((c) => [c.id, c]));

  const rows: readonly {
    id: string;
    label: string;
    command: string | null;
    client: McpClientStatus | undefined;
    check: CliAgentCheck | undefined;
  }[] = [
    {
      id: "claude",
      label: "Claude Code",
      command: stdio.claude,
      client: clientById.get("claude"),
      check: checkById.get("claude"),
    },
    {
      id: "codex",
      label: "Codex CLI",
      command: stdio.codex,
      client: clientById.get("codex"),
      check: checkById.get("codex"),
    },
    {
      id: "agy",
      label: "agy",
      command: null,
      client: clientById.get("agy"),
      check: checkById.get("agy"),
    },
  ];

  return (
    <div className="mcp-panel">
      <div className="mcp-client-row">
        <Status tone="success" icon="●">
          Listening on this computer only
        </Status>
        {(access.detectClients || access.checkCliAgents) && (
          <Button variant="ghost" size="sm" loading={checking} onClick={() => void loadProbes()}>
            Check again
          </Button>
        )}
      </div>

      {actionError && (
        <SlimAlert
          tone="danger"
          title="Could not update client config"
          onDismiss={() => setActionError(null)}
        >
          {actionError}
        </SlimAlert>
      )}
      {notice && <SlimAlert tone="success" title={notice} onDismiss={() => setNotice(null)} />}
      {connection.shimPath === null && (
        <SlimAlert tone="warning" title="Helper missing">
          Build <code>mcp-stdio-shim</code> with <code>cargo build -p mcp-stdio-shim</code> or put
          it on PATH.
        </SlimAlert>
      )}

      <div className="mcp-client-list">
        {rows.map(({ id, label, command, client, check }) => {
          const isExpanded = expanded.has(id);
          const isConfirming = confirmId === id && client !== undefined;
          const badge = check ? healthBadge(check) : null;
          const registered = client?.registered ?? check?.mcpRegistered ?? false;
          const unhealthy =
            check !== undefined &&
            (check.status === "permission_denied" ||
              check.status === "not_executable" ||
              check.status === "not_installed");
          const canRegister = Boolean(
            access.registerClient && client && client.shimReady && !registered,
          );

          return (
            <section key={id} className="mcp-client-card" aria-label={label}>
              <div className="mcp-client-row">
                <div className="mcp-client-info">
                  <div className="mcp-client-title-row">
                    <span className="mcp-client-name">{label}</span>
                    {unhealthy && badge ? (
                      <>
                        <Badge tone={badge.tone}>{badge.label}</Badge>
                        {registered && <Badge tone="neutral">Configured</Badge>}
                      </>
                    ) : registered ? (
                      <Badge tone="success">Connected</Badge>
                    ) : badge ? (
                      <Badge tone={badge.tone}>{badge.label}</Badge>
                    ) : null}
                  </div>
                  {check?.recommendedFix && (!registered || unhealthy) && (
                    <span className="mcp-client-sub">{check.recommendedFix}</span>
                  )}
                </div>
                <div className="mcp-client-actions">
                  {canRegister && (
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => {
                        setActionError(null);
                        setConfirmId(isConfirming ? null : id);
                      }}
                    >
                      Connect
                    </Button>
                  )}
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-expanded={isExpanded}
                    onClick={() => toggleDetails(id)}
                  >
                    Details
                  </Button>
                </div>
              </div>

              {isConfirming && client && (
                <div className="mcp-confirm-strip">
                  <span className="mcp-client-sub">Writes to {client.configPath}:</span>
                  <CodeBlock copyable={false} className="mcp-command">
                    {client.entryPreview}
                  </CodeBlock>
                  <div className="mcp-actions">
                    <Button
                      variant="primary"
                      size="sm"
                      loading={writingId === client.id}
                      onClick={() => void handleRegister(client)}
                    >
                      Write config
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={writingId === client.id}
                      onClick={() => setConfirmId(null)}
                    >
                      Cancel
                    </Button>
                  </div>
                </div>
              )}

              {isExpanded &&
                (command !== null ? (
                  <CopyableText
                    label={`${label} command`}
                    value={command}
                    format="text"
                    truncate
                    copyLabel={`Copy ${label} command`}
                  />
                ) : (
                  <AgyCommand access={access} connection={connection} />
                ))}
            </section>
          );
        })}
      </div>

      <CopyableText
        label="Endpoint"
        value={connection.url}
        linkify={false}
        copyLabel="Copy endpoint"
      />
    </div>
  );
}

function AgyCommand({
  access,
  connection,
}: McpConnectionPanelProps & { connection: McpConnection }) {
  const [token, setToken] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const attempt = async (action: () => Promise<void>) => {
    setError(null);
    setCopied(false);
    try {
      await action();
    } catch (err) {
      setError(parseErrorPayload(err).message);
    }
  };
  // One read at a time, or a late second answer would show the token again after Hide.
  const reading = useRef(false);
  const toggle = () =>
    attempt(async () => {
      if (reading.current) return;
      reading.current = true;
      try {
        setToken(token === null ? await access.sessionToken() : null);
      } finally {
        reading.current = false;
      }
    });
  const copy = () =>
    attempt(async () => {
      const command = access.sessionToken().then((secret) => agyCommand(connection, secret));
      const text = command.then((value) => new Blob([value], { type: "text/plain" }));
      // WebKit only allows a copy that starts inside the click, so the text goes in as a promise.
      await Promise.all([
        command,
        navigator.clipboard.write([new ClipboardItem({ "text/plain": text })]),
      ]);
      setCopied(true);
    });

  return (
    <div className="mcp-client">
      <CodeBlock copyable={false} className="mcp-command">
        {agyCommand(connection, token ?? TOKEN_MASK)}
      </CodeBlock>
      <div className="mcp-actions">
        <Button variant="secondary" size="sm" onClick={copy}>
          Copy agy command
        </Button>
        <Button variant="ghost" size="sm" onClick={toggle}>
          {token === null ? "Show token" : "Hide token"}
        </Button>
        <output>{copied && "Copied, token included."}</output>
      </div>
      {error && <Failure title="The token wasn't copied or shown" message={error} />}
      <p className="mcp-note">
        Run this one again each time Cartridge restarts: its port and token change.
      </p>
    </div>
  );
}

const Failure = ({ title, message }: { title: string; message: string }) => (
  <SlimAlert role="alert" tone="danger" title={title}>
    {message}
  </SlimAlert>
);
