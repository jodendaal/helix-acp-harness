export type PermissionPolicy = "ask" | "allow_all";

export type PermissionScope =
  | "once"
  | "session_tool"
  | "session_all"
  | "project_tool"
  | "project_all"
  | "global_tool";

export interface PermissionRule {
  id: string;
  scope: string;
  project_id: string | null;
  tool_name: string;
  created_at: string;
}

export interface Project {
  id: string;
  name: string;
  description: string;
  instructions: string;
  working_dir: string;
  default_agent_connection_id: string | null;
  default_config_options: string;
  permission_policy: PermissionPolicy;
  memory_provider?: string | null;
  memory_bank_id?: string | null;
  enabled_mcp_server_ids?: string;
  created_at: string;
  updated_at: string;
}

export interface Skill {
  id: string;
  project_id: string;
  name: string;
  content: string;
  created_at: string;
}

export interface Session {
  id: string;
  project_id: string | null;
  title: string;
  agent_connection_id: string | null;
  acp_session_id: string | null;
  worktree_path?: string | null;
  worktree_branch?: string | null;
  parent_session_id?: string | null;
  enabled_mcp_server_ids?: string | null;
  created_at: string;
  updated_at: string;
}

export type McpTransport = "stdio" | "http";

export interface McpServer {
  id: string;
  name: string;
  transport: McpTransport | string;
  config: string;
  enabled_by_default: boolean;
  created_at: string;
  updated_at: string;
}

export interface BrowserConfig {
  enabled: boolean;
  headless: boolean;
  executablePath: string;
  allowedDomains: string[];
}

export interface DetectedShell {
  id: string;
  name: string;
  executable: string;
}

export interface TerminalConfig {
  preferredShell: string;
}

export interface BrowserElementRef {
  refId: string;
  tag: string;
  role: string;
  text: string;
  selector: string;
}

export interface BrowserActionLog {
  timestamp: string;
  action: string;
  detail: string;
}

export interface BrowserCursor {
  x: number;
  y: number;
  viewportWidth: number;
  viewportHeight: number;
  label: string;
}

export interface BrowserState {
  sessionId?: string | null;
  url: string;
  title: string;
  screenshotBase64: string | null;
  elements: BrowserElementRef[];
  logs: BrowserActionLog[];
  cursor?: BrowserCursor | null;
  isOpen: boolean;
  headless: boolean;
}

export interface PlanEntry {
  content: string;
  status: string;
  priority?: string;
}

export interface Message {
  id: string;
  session_id: string;
  role: string;
  content: string;
  attachments?: string;
  created_at: string;
}

export type Transport =
  | "stdio"
  | "http"
  | "websocket"
  | "hermes-gateway"
  | "devin-cloud";

export interface AgentConnection {
  id: string;
  name: string;
  transport: Transport;
  config: string;
  is_default: boolean;
  default_config_options: string;
  created_at: string;
}

export interface AgentTestResult {
  ok: boolean;
  needsAuth: boolean;
  message: string;
  configOptions: SessionConfigOption[];
}

export interface DetectedAcpAgent {
  presetId: string;
  label: string;
  command: string;
  args: string[];
  source: "binary" | "app_bundle" | "npx" | "npx_companion" | string;
  version?: string | null;
  alreadyConfigured: boolean;
  authHint?: string | null;
}

export interface BulkAgentSpec {
  name: string;
  transport: string;
  command: string;
  args: string[];
}

export interface AgentAuthMethodInfo {
  id: string;
  name: string;
  description?: string | null;
  kind: "oauth_code" | "oauth_loopback" | "acp_agent" | "terminal" | "credentials" | string;
}

export interface AuthCredentialField {
  key: string;
  label: string;
  placeholder?: string | null;
  secret: boolean;
  required: boolean;
}

export type AgentAuthInteraction =
  | {
      type: "browser_url";
      url: string;
      mode: "auto_callback" | "paste_code" | "paste_callback_url";
      prompt: string;
    }
  | {
      type: "terminal";
      outputChunk: string;
      transcript: string;
      detectedUrls: string[];
    }
  | {
      type: "credentials";
      fields: AuthCredentialField[];
    };

export interface AgentAuthStateEvent {
  flowId: string;
  agentConnectionId: string;
  phase: "idle" | "starting" | "waiting" | "verifying" | "succeeded" | "failed" | "cancelled";
  message?: string | null;
  interaction?: AgentAuthInteraction | null;
}

export interface ConfigOptionChoice {
  value: string;
  name: string;
  description?: string;
  group?: string;
}

export interface SessionConfigOption {
  id: string;
  name: string;
  category?: string;
  type: string;
  currentValue: string;
  options: ConfigOptionChoice[];
}

export interface PermissionOption {
  optionId: string;
  name: string;
  kind?: string;
}

export interface PermissionRequestEvent {
  requestId: string;
  sessionId: string;
  title: string;
  toolName?: string;
  kind?: string;
  rawInput?: unknown;
  options: PermissionOption[];
  parentSessionId?: string;
  teamworkRunId?: string;
  taskKey?: string;
  workerRole?: string;
}

export interface ToolCallState {
  toolCallId: string;
  title: string;
  name?: string;
  status: string;
  kind?: string;
  command?: string;
  output?: string;
}

export interface AcpLogEntry {
  sessionId: string;
  timestamp: string;
  direction: string;
  summary: string;
  raw: string;
}

export interface AcpConsoleEntry {
  sessionId: string;
  timestamp: string;
  source: string;
  title?: string;
  text: string;
}

export interface AvailableCommand {
  name: string;
  description: string;
  inputHint?: string;
}

export interface AcpListedSession {
  sessionId: string;
  cwd: string;
  title?: string;
  updatedAt?: string;
}

export interface PromptAttachment {
  kind: "image" | "file";
  data: string;
  mimeType: string;
  name?: string;
  size?: number;
}

export interface FileChangeEntry {
  path: string;
  status: "added" | "modified" | "deleted" | string;
  added: number;
  removed: number;
  diff: string;
}

export interface SubagentTranscriptEntry {
  stepIndex: number;
  kind: "thought" | "tool" | "output" | "response" | string;
  status: string;
  timestamp: string;
  title: string;
  text: string;
}

export interface SubagentActivitySnapshot {
  conversationId: string;
  status: "running" | "done" | string;
  entries: SubagentTranscriptEntry[];
}

export interface AcpSubagentState {
  sessionId: string;
  parentSessionId?: string;
  title?: string;
  description?: string;
  status: "running" | "completed" | "failed" | "cancelled" | string;
  stopReason?: string;
  error?: string;
  cwd?: string;
  prompt?: string;
  output?: string;
}

export interface SwarmMemberSnapshot {
  name: string;
  role: string;
  conversationId: string;
  status: "running" | "waiting" | "killed" | "stopped" | "completed" | string;
}

export interface MemoryScope {
  scope: "global" | "project" | string;
  projectId?: string | null;
  bankId?: string | null;
}

export interface MemoryItem {
  id: string;
  scope: string;
  projectId?: string | null;
  content: string;
  tags: string[];
  source: string;
  pinned: boolean;
  score?: number | null;
  createdAt: string;
  updatedAt: string;
}

export interface MemoryCapabilities {
  supportsReflect: boolean;
  supportsGraph: boolean;
  supportsList: boolean;
  supportsForget: boolean;
  supportsClear: boolean;
  supportsPin: boolean;
}

export interface MemoryHealth {
  ok: boolean;
  provider: string;
  message: string;
}

export interface MemoryReflectResult {
  text: string;
  basedOn: string[];
}

export interface HindsightBank {
  bankId: string;
  name?: string | null;
}

export type UsageTimeframe = "24h" | "7d" | "30d" | "all";

export interface DailyUsageBucket {
  date: string;
  turns: number;
  steps: number;
  totalTokens: number;
  llmMs: number;
  toolMs: number;
}

export interface AgentUsageSummary {
  agentName: string;
  modelId?: string | null;
  turns: number;
  steps: number;
  totalTokens: number;
  outputTokens: number;
  llmMs: number;
  avgTps?: number | null;
}

export interface SessionUsageSummary {
  sessionId: string;
  sessionTitle: string;
  projectName?: string | null;
  turns: number;
  steps: number;
  totalTokens: number;
  llmMs: number;
  toolMs: number;
  lastActiveAt: string;
}

export interface UsageReport {
  timeframe: UsageTimeframe | string;
  totalSessions: number;
  totalTurns: number;
  totalSteps: number;
  totalLlmMs: number;
  totalToolMs: number;
  avgTtftMs?: number | null;
  avgTps?: number | null;
  inputTokens: number;
  outputTokens: number;
  cachedReadTokens: number;
  totalTokens: number;
  cacheHitPercent?: number | null;
  daily: DailyUsageBucket[];
  byAgent: AgentUsageSummary[];
  topSessions: SessionUsageSummary[];
}

export interface MemoryConfig {
  provider: "local" | "hindsight" | "none" | string;
  retrievalMode: "mcp" | "auto_recall" | "both" | "manual" | string;
  autoRetain: boolean;
  maxRecallItems: number;
  hindsightBaseUrl: string;
  hindsightApiKey: string;
  hindsightDefaultBank: string;
}

export interface EmbeddedServerStatus {
  enabled: boolean;
  running: boolean;
  host: string;
  port: number;
  localUrl: string;
  lanUrl?: string | null;
  error?: string | null;
}

export interface EmbeddedPairingCodeInfo {
  code: string;
  expiresAt: string;
  pairingUrl: string;
  qrSvg?: string | null;
}

export interface TeamRoleConfig {
  role: string;
  label: string;
  agentConnectionId?: string | null;
  configOptions: Record<string, string>;
  instructions: string;
  enabled?: boolean;
}

export interface TeamPreset {
  id: string;
  name: string;
  description: string;
  project_id?: string | null;
  roles_json: string;
  max_parallel_workers: number;
  max_retries: number;
  auto_run_plan: boolean;
  auto_approve_workers: boolean;
  is_default: boolean;
  created_at: string;
  updated_at: string;
}

export interface TeamPresetInput {
  name: string;
  description?: string;
  projectId?: string | null;
  roles: TeamRoleConfig[];
  maxParallelWorkers?: number;
  maxRetries?: number;
  autoRunPlan?: boolean;
  autoApproveWorkers?: boolean;
  isDefault?: boolean;
}

export interface WorkspaceFileContent {
  path: string;
  relativePath: string;
  content: string;
  sizeBytes: number;
  truncated: boolean;
  isBinary: boolean;
  language: string;
  imageDataUrl?: string | null;
}

export interface WorkspaceFileDownload {
  name: string;
  mimeType: string;
  base64Data: string;
  sizeBytes: number;
}

export interface SavedDownloadResult {
  savedPath: string;
  fileName: string;
  sizeBytes: number;
}

export interface GenerateTeamPresetInput {
  description: string;
  projectId?: string | null;
  agentConnectionId?: string | null;
  currentConfig?: {
    roles: TeamRoleConfig[];
    maxParallelWorkers: number;
    maxRetries: number;
    autoRunPlan: boolean;
    autoApproveWorkers: boolean;
  } | null;
  currentPresetName?: string | null;
}

export interface GeneratedTeamPreset {
  name: string;
  description: string;
  roles: TeamRoleConfig[];
  maxParallelWorkers: number;
  maxRetries: number;
  autoRunPlan: boolean;
  autoApproveWorkers: boolean;
}

export interface TeamworkRunConfig {
  roles: TeamRoleConfig[];
  maxParallelWorkers: number;
  maxRetries: number;
  autoRunPlan: boolean;
  autoApproveWorkers: boolean;
}

export type TeamworkRunStatus =
  | "planning"
  | "awaiting_approval"
  | "running"
  | "synthesizing"
  | "completed"
  | "paused"
  | "failed"
  | "cancelled";

export interface TeamworkRun {
  id: string;
  session_id: string;
  preset_id?: string | null;
  goal_prompt: string;
  status: TeamworkRunStatus | string;
  config_json: string;
  error?: string | null;
  created_at: string;
  updated_at: string;
}

export type TeamworkTaskStatus =
  | "pending"
  | "in_progress"
  | "rework"
  | "needs_rework"
  | "completed"
  | "failed"
  | "blocked"
  | "skipped";

export interface TeamworkTask {
  id: string;
  run_id: string;
  task_key: string;
  title: string;
  description: string;
  acceptance_criteria: string;
  assigned_role: string;
  agent_connection_id?: string | null;
  config_options_json?: string;
  depends_on_json: string;
  status: TeamworkTaskStatus | string;
  use_worktree: boolean;
  worker_session_id?: string | null;
  worktree_branch?: string | null;
  worktree_merged: boolean;
  retry_count: number;
  max_retries: number;
  result_summary?: string | null;
  rework_feedback?: string | null;
  position: number;
  created_at: string;
  updated_at: string;
}

export interface TeamworkNote {
  id: string;
  run_id: string;
  task_id?: string | null;
  author_role: string;
  author_label: string;
  kind: "handoff" | "finding" | "rework_request" | "question" | "status" | string;
  content: string;
  created_at: string;
}

export interface TeamworkTaskStats {
  taskId: string;
  turns: number;
  steps: number;
  inputTokens: number;
  outputTokens: number;
  cachedReadTokens: number;
  totalTokens: number;
  llmMs: number;
  toolMs: number;
}

export interface TeamworkRunStats {
  runId: string;
  totalTurns: number;
  totalSteps: number;
  inputTokens: number;
  outputTokens: number;
  cachedReadTokens: number;
  totalTokens: number;
  totalLlmMs: number;
  totalToolMs: number;
  plannerTokens: number;
  byTask: Record<string, TeamworkTaskStats>;
}

export interface TeamworkArtifactFile {
  name: string;
  path: string;
  sizeBytes: number;
}

export interface TeamworkRunSnapshot {
  run: TeamworkRun;
  tasks: TeamworkTask[];
  notes: TeamworkNote[];
  stats?: TeamworkRunStats;
  artifacts?: TeamworkArtifactFile[];
}

export interface StartTeamworkRunInput {
  sessionId: string;
  goalPrompt: string;
  presetId?: string | null;
  roles?: TeamRoleConfig[];
  maxParallelWorkers?: number;
  maxRetries?: number;
  autoRunPlan?: boolean;
  autoApproveWorkers?: boolean;
}

export interface UpsertTeamworkTaskInput {
  taskKey: string;
  title: string;
  description?: string;
  acceptanceCriteria?: string;
  assignedRole: string;
  agentConnectionId?: string | null;
  dependsOn?: string[];
  useWorktree?: boolean;
}

export interface UpdateTeamworkTaskPatch {
  title?: string;
  description?: string;
  acceptanceCriteria?: string;
  assignedRole?: string;
  agentConnectionId?: string | null;
  configOptions?: Record<string, string>;
  dependsOn?: string[];
  useWorktree?: boolean;
}

export interface SecretMetadata {
  id: string;
  name: string;
  description: string;
  created_at: string;
  updated_at: string;
}

export interface SecretSummary {
  id: string;
  name: string;
  description: string;
  used_by: string[];
  created_at: string;
  updated_at: string;
}

export interface SecretStoreInfo {
  backend: string;
}

export interface CompactionItem {
  compactionId: string;
  status: "in_progress" | "completed" | "failed" | "cancelled" | string;
  summary?: string | null;
  error?: string | null;
  beforeTokens?: number | null;
  afterTokens?: number | null;
}

export interface SessionLiveState {
  sessionId: string;
  isRunning: boolean;
  startedAtMs: number;
  streamingText: string;
  streamingThought: string;
  toolCalls: ToolCallState[];
  plan: PlanEntry[];
  subagents: AcpSubagentState[];
  compactions?: CompactionItem[];
  pendingPermissions?: PermissionRequestEvent[];
}

export interface ActiveSessionsSummary {
  promptSessionIds: string[];
  teamworkSessionIds: string[];
  pendingPermissionSessionIds?: string[];
}

export interface AppControlConfig {
  enabled: boolean;
}

export type AppControlErrorCode =
  | "APP_CONTROL_DISABLED"
  | "UNKNOWN_TOOL"
  | "INVALID_PARAMS"
  | "NO_FRONTEND_CONNECTED"
  | "FRONTEND_TIMEOUT"
  | "NOT_FOUND"
  | "ACTION_FAILED"
  | "INTERNAL_ERROR";

export interface AppControlRequestEvent {
  requestId: string;
  sessionId: string | null;
  action: string;
  params: Record<string, unknown>;
}

export interface FilesystemEntry {
  name: string;
  path: string;
  isDir: boolean;
}

export interface FilesystemRoot {
  name: string;
  path: string;
}

export interface FilesystemListResponse {
  currentPath: string;
  parentPath: string | null;
  roots: FilesystemRoot[];
  entries: FilesystemEntry[];
}

// Source Control (GitHub & Azure DevOps Pull Requests & Issues / Work Items)
export type SourceControlProviderKind = "github" | "azure_devops";

export interface SourceControlConfig {
  id: string;
  provider: SourceControlProviderKind | string;
  host: string;
  authMode: "auto" | "secret" | "env" | "cli" | string;
  tokenRef: string;
  enabled: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface ProjectSourceControl {
  projectId: string;
  provider: SourceControlProviderKind | string;
  host: string;
  repoPath: string;
  issueScope: string;
  defaultBranch: string;
  autoDetected: boolean;
  enabled: boolean;
  updatedAt: string;
}

export interface DetectedRepository {
  provider: SourceControlProviderKind;
  host: string;
  repoPath: string;
  issueScope: string;
  remoteUrl: string;
  defaultBranch?: string | null;
}

export interface ProjectGitBranches {
  currentBranch?: string | null;
  defaultBranch?: string | null;
  branches: string[];
}

export interface AuthProbeResult {
  ok: boolean;
  provider: SourceControlProviderKind;
  host: string;
  account?: string | null;
  source?: string | null;
  detail: string;
}

export interface SessionSourceControlLink {
  id: string;
  sessionId: string;
  linkType: "pull_request" | "issue" | string;
  provider: SourceControlProviderKind | string;
  host: string;
  scope: string;
  itemKey: string;
  title: string;
  url: string;
  state: string;
  linkSource: string;
  createdAt: string;
  updatedAt: string;
}

export interface PullRequestCapabilities {
  create: boolean;
  comment: boolean;
  review: boolean;
  merge: boolean;
  diff: boolean;
  checks: boolean;
  draft: boolean;
}

export interface PullRequestActor {
  login: string;
  displayName?: string | null;
  avatarUrl?: string | null;
}

export interface PullRequestLabel {
  name: string;
  color?: string | null;
}

export interface PullRequestSummary {
  provider: SourceControlProviderKind;
  number: number;
  title: string;
  url: string;
  state: "open" | "merged" | "closed" | string;
  isDraft: boolean;
  headBranch: string;
  baseBranch: string;
  author?: PullRequestActor | null;
  labels: PullRequestLabel[];
  checksState?: "passing" | "failing" | "pending" | "none" | string | null;
  reviewDecision?: "approved" | "changes_requested" | "pending" | string | null;
  createdAt: string;
  updatedAt: string;
}

export interface PullRequestReviewer {
  actor: PullRequestActor;
  status: "approved" | "changes_requested" | "commented" | "pending" | string;
}

export interface PullRequestCheck {
  name: string;
  status: "passing" | "failing" | "pending" | "neutral" | string;
  detail?: string | null;
  url?: string | null;
}

export interface PullRequestComment {
  id: string;
  threadId?: string | null;
  author?: PullRequestActor | null;
  body: string;
  filePath?: string | null;
  line?: number | null;
  isResolved?: boolean | null;
  createdAt: string;
  updatedAt: string;
}

export interface PullRequestDetail {
  summary: PullRequestSummary;
  body: string;
  mergeable?: boolean | null;
  headSha?: string | null;
  reviewers: PullRequestReviewer[];
  checks: PullRequestCheck[];
  comments: PullRequestComment[];
  capabilities: PullRequestCapabilities;
}

export interface PullRequestListFilter {
  state?: "open" | "merged" | "closed" | "all";
  involvement?: "all" | "authored" | "review_requested";
  search?: string;
  headBranch?: string;
  limit?: number;
  page?: number;
}

export interface PullRequestPage {
  items: PullRequestSummary[];
  hasMore: boolean;
  capabilities: PullRequestCapabilities;
}

export interface CreatePullRequestInput {
  title: string;
  body: string;
  headBranch: string;
  baseBranch: string;
  isDraft?: boolean;
}

export interface IssueCapabilities {
  create: boolean;
  comment: boolean;
  setState: boolean;
  labels: boolean;
  workItemTypes: boolean;
  linkedPullRequests: boolean;
}

export interface IssueStateOption {
  name: string;
  category: "open" | "in_progress" | "closed" | string;
}

export interface IssueLinkedPullRequest {
  number: number;
  title?: string | null;
  url: string;
  state?: string | null;
}

export interface IssueSummary {
  provider: SourceControlProviderKind;
  key: string;
  displayKey: string;
  title: string;
  url: string;
  state: string;
  stateCategory: "open" | "in_progress" | "closed" | string;
  workItemType?: string | null;
  author?: PullRequestActor | null;
  assignees: PullRequestActor[];
  labels: PullRequestLabel[];
  commentCount: number;
  createdAt: string;
  updatedAt: string;
}

export interface IssueComment {
  id: string;
  author?: PullRequestActor | null;
  body: string;
  createdAt: string;
  updatedAt: string;
}

export interface IssueDetail {
  summary: IssueSummary;
  body: string;
  states: IssueStateOption[];
  comments: IssueComment[];
  linkedPullRequests: IssueLinkedPullRequest[];
  capabilities: IssueCapabilities;
}

export interface IssueListFilter {
  state?: "open" | "closed" | "all";
  involvement?: "all" | "assigned" | "authored";
  search?: string;
  labels?: string[];
  limit?: number;
  page?: number;
}

export interface IssuePage {
  items: IssueSummary[];
  hasMore: boolean;
  capabilities: IssueCapabilities;
}

export interface CreateIssueInput {
  title: string;
  body: string;
  labels?: string[];
  workItemType?: string;
}

export interface ChatMacro {
  id: string;
  trigger: string;
  description: string;
  template: string;
  created_at: string;
  updated_at: string;
}

export interface VoiceModelStatus {
  modelId: string;
  modelName: string;
  installed: boolean;
  loaded: boolean;
  downloading: boolean;
  downloadedBytes: number;
  totalBytes: number;
  sizeOnDiskBytes: number;
  modelDir: string;
  currentFile?: string | null;
  error?: string | null;
}

export interface VoiceDownloadProgressEvent {
  modelId: string;
  status: "downloading" | "ready" | "cancelled" | "error" | string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  currentFile?: string | null;
  error?: string | null;
}

export interface VoiceTranscriptionResult {
  text: string;
  durationMs: number;
}

export interface LiquidAudioConfig {
  managed: boolean;
  endpointUrl: string;
  model: string;
  voice: string;
  apiKey?: string | null;
  customBinaryPath?: string | null;
}

export interface LiquidAudioStatus {
  modelId: string;
  modelName: string;
  modelInstalled: boolean;
  runnerInstalled: boolean;
  runnerAutoDownloadSupported: boolean;
  runnerPath?: string | null;
  running: boolean;
  endpointUrl?: string | null;
  downloading: boolean;
  downloadedBytes: number;
  totalBytes: number;
  sizeOnDiskBytes: number;
  modelDir: string;
  currentFile?: string | null;
  error?: string | null;
}

export interface LiquidAudioProgressEvent {
  status: "downloading" | "ready" | "cancelled" | "error" | string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  currentFile?: string | null;
  error?: string | null;
}

export interface OpenAiCompatibleVoiceConfig {
  endpointUrl: string;
  model: string;
  apiKey?: string | null;
  ttsEndpointUrl?: string | null;
  ttsModel?: string | null;
  ttsVoice?: string | null;
}

export interface VoiceModeConfig {
  backendId: string;
  autoListen: boolean;
  silenceTimeoutMs: number;
  announcePermissions: boolean;
  announceQuestions: boolean;
  announceCompletion: boolean;
  useKokoroTts?: boolean;
  kokoroVoice?: string;
  kokoroSpeed?: number;
  liquidAudio: LiquidAudioConfig;
  openaiCompatible: OpenAiCompatibleVoiceConfig;
}

export interface KokoroVoiceOption {
  id: string;
  label: string;
  accent: string;
}

export interface KokoroTtsStatus {
  modelId: string;
  modelName: string;
  supported: boolean;
  installed: boolean;
  loaded: boolean;
  downloading: boolean;
  downloadedBytes: number;
  totalBytes: number;
  sizeOnDiskBytes: number;
  modelDir: string;
  voices: KokoroVoiceOption[];
  currentFile?: string | null;
  error?: string | null;
}

export interface KokoroDownloadProgressEvent {
  modelId: string;
  status: "downloading" | "ready" | "cancelled" | "error" | string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  currentFile?: string | null;
  error?: string | null;
}

export interface KokoroSynthesizeResult {
  audioBase64: string;
  audioMime: string;
  sampleRate: number;
  durationMs: number;
}

export interface VoiceBackendInfo {
  id: string;
  displayName: string;
  description: string;
  supportsNativeAudioIn: boolean;
  supportsNativeAudioOut: boolean;
  requiresEndpoint: boolean;
  requiresLocalStt: boolean;
}

export interface VoiceBackendCheckResult {
  backendId: string;
  ready: boolean;
  message: string;
  latencyMs?: number | null;
}

export interface VoicePendingQuestion {
  question: string;
  options: string[];
}

export interface VoicePermissionOption {
  optionId: string;
  name: string;
  kind?: string | null;
}

export interface VoicePermissionSummary {
  requestId: string;
  title: string;
  toolName?: string | null;
  options: VoicePermissionOption[];
}

export interface VoiceTurnInput {
  audioBase64?: string | null;
  sampleRate?: number;
  text?: string | null;
}

export type VoiceAction =
  | { type: "none" }
  | { type: "sendPrompt"; prompt: string }
  | { type: "statusSummary" }
  | {
      type: "resolvePermission";
      requestId: string;
      optionId: string;
      scope?: string | null;
    }
  | { type: "answerQuestion"; answer: string }
  | { type: "cancelTurn" };

export interface VoiceTurnOutput {
  userTranscript?: string | null;
  assistantSpeechText: string;
  assistantAudioBase64?: string | null;
  assistantAudioMime?: string | null;
  action: VoiceAction;
  backendId: string;
  latencyMs: number;
}

export type VoiceProactiveEvent =
  | { kind: "permissionRequested"; permission: VoicePermissionSummary }
  | { kind: "questionAsked"; questions: VoicePendingQuestion[] }
  | { kind: "turnCompleted"; summarySource: string; failed?: boolean };

export interface VoiceAnnouncementOutput {
  speechText: string;
  audioBase64?: string | null;
  audioMime?: string | null;
  backendId: string;
  latencyMs: number;
}

export interface ProjectDevinConfig {
  projectId: string;
  orgId: string;
  repos: string[];
  playbookId: string;
  playbookTitle: string;
  snapshotId: string;
  snapshotName: string;
  maxAcuLimit?: number | null;
  tags: string[];
  updatedAt: string;
}

export interface DevinPullRequest {
  prUrl: string;
  prState?: string | null;
}

export interface DevinSessionInfo {
  sessionId: string;
  orgId?: string | null;
  status: string;
  statusDetail?: string | null;
  title?: string | null;
  url?: string | null;
  acusConsumed?: number | null;
  sessionSize?: string | null;
  numUserMessages?: number | null;
  numDevinMessages?: number | null;
  devinMode?: string | null;
  pullRequests: DevinPullRequest[];
  tags: string[];
  createdAt?: unknown;
  updatedAt?: unknown;
}

export interface DevinRepository {
  id?: string | null;
  fullName: string;
  url?: string | null;
  defaultBranch?: string | null;
}

export interface DevinPlaybook {
  playbookId: string;
  title: string;
  body?: string | null;
}

export interface DevinBlueprint {
  id: string;
  name: string;
  description?: string | null;
  status?: string | null;
}

export interface DevinOrgResources {
  repositories: DevinRepository[];
  playbooks: DevinPlaybook[];
  blueprints: DevinBlueprint[];
}
