# Windows launch smoke test for the released NSIS installer (throwaway QA branch).
$ErrorActionPreference = 'Stop'
$out = Join-Path $env:GITHUB_WORKSPACE 'qa-out'
New-Item -ItemType Directory -Force $out | Out-Null
function Step($name) { Write-Host "`n===== $name =====" }
function Check($ok, $what) { if ($ok) { Write-Host "PASS $what" } else { Write-Host "FAIL $what"; $script:failed += $what } }
$failed = @()

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $out "$name.png")); $g.Dispose(); $bmp.Dispose()
}
function Click($x, $y) { [W]::SetCursorPos($x, $y) | Out-Null; [W]::mouse_event(2,0,0,0,[IntPtr]::Zero); [W]::mouse_event(4,0,0,0,[IntPtr]::Zero); Start-Sleep -Milliseconds 800 }

Step 'install NSIS'
$setup = Get-ChildItem installer -Recurse -Filter '*-setup.exe' | Select-Object -First 1
Start-Process $setup.FullName -ArgumentList '/S' -Wait
$roots = @("$env:LOCALAPPDATA\Cutokyo", "$env:LOCALAPPDATA\Programs\Cutokyo", "$env:ProgramFiles\Cutokyo")
$cli = Get-ChildItem $roots -Filter cutokyo.exe -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
$desktop = Get-ChildItem $roots -Filter cutokyo-desktop.exe -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
Check ($cli -and $desktop) "installer placed cutokyo.exe and cutokyo-desktop.exe ($($cli.FullName))"
$cli = $cli.FullName; $desktop = $desktop.FullName
& $cli version

Step 'install agents'
npm install -g @anthropic-ai/claude-code @openai/codex opencode-ai 2>&1 | Select-Object -Last 3
claude --version; codex --version; opencode --version

Step 'CLI setup + capture for all three agents'
& $cli setup --json | Out-File (Join-Path $out 'setup.json')
foreach ($h in 'claude_code', 'codex', 'opencode') {
  $r = & $cli capture-setup --harness $h --json | ConvertFrom-Json
  Check ($r.ok -and $r.data.verified) "capture-setup $h verified"
  if (-not $r.ok) { $r | ConvertTo-Json -Depth 8 | Write-Host }
}
$r = & $cli mcp enable --json | ConvertFrom-Json
Check $r.ok 'mcp enable'
$claudeSettings = Get-Content "$HOME\.claude\settings.json" -Raw | ConvertFrom-Json
$codexHooks = Get-Content "$HOME\.codex\hooks.json" -Raw | ConvertFrom-Json
$plugin = Get-ChildItem "$HOME\.config\opencode" -Recurse -Filter cutokyo.ts -ErrorAction SilentlyContinue | Select-Object -First 1
Check ($null -ne $plugin) "OpenCode plugin written ($($plugin.FullName))"
$claudeCmd = $claudeSettings.hooks.UserPromptSubmit[0].hooks[0].command
$codexCmd = $codexHooks.hooks.UserPromptSubmit[0].hooks[0].command
Write-Host "claude hook: $claudeCmd"; Write-Host "codex hook: $codexCmd"
Check ($claudeCmd -like "*$cli*") 'Claude hook runs the installed cutokyo.exe'
$mcp = (Get-Content "$HOME\.claude.json" -Raw | ConvertFrom-Json).mcpServers.'cutokyo-search'
Check ($null -ne $mcp) 'Claude MCP entry registered'

Step 'fire the registered hook commands through cmd /C'
$proj = "$HOME\win proj"; New-Item -ItemType Directory -Force $proj | Out-Null
$sid = [guid]::NewGuid().ToString()
$claudeTranscript = "$HOME\.claude\projects\win\$sid.jsonl"
New-Item -ItemType Directory -Force (Split-Path $claudeTranscript) | Out-Null
'' | Set-Content $claudeTranscript
$payload = @{ session_id = $sid; cwd = $proj; transcript_path = $claudeTranscript; hook_event_name = 'UserPromptSubmit'; prompt = 'WINHOOK claude needle'; prompt_id = 'p1' } | ConvertTo-Json -Compress
$hk = $claudeSettings.hooks.UserPromptSubmit[0].hooks[0]
$hk | ConvertTo-Json -Depth 6 | Write-Host
if ($hk.args) { $payload | & $hk.command @($hk.args) } else { $payload | cmd /C $hk.command }
Check ($LASTEXITCODE -eq 0) 'Claude UserPromptSubmit hook exit 0'
$payload = @{ session_id = 'codex-win-1'; cwd = $proj; hook_event_name = 'UserPromptSubmit'; prompt = 'WINHOOK codex needle' } | ConvertTo-Json -Compress
$payload | cmd /C $codexCmd; Check ($LASTEXITCODE -eq 0) 'Codex UserPromptSubmit hook exit 0'
& $cli drain --json | Out-File (Join-Path $out 'drain.json')
$raw = & $cli sessions search --query WINHOOK --json | Out-String
Write-Host $raw.Substring(0, [Math]::Min(1500, $raw.Length))
$s = $raw | ConvertFrom-Json
$harnesses = @($s.data.sessions | ForEach-Object { $_.harness }) | Sort-Object -Unique
Write-Host "hook sessions: $($harnesses -join ',')"
Check (($raw -match 'claude_code') -and ($raw -match '"codex"')) 'hook events reach search for Claude and Codex'

Step 'history import from Windows agent folders'
$hid = '6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b'
$hist = "$HOME\.claude\projects\C--hist\$hid.jsonl"
New-Item -ItemType Directory -Force (Split-Path $hist) | Out-Null
$u = @{ type = 'user'; uuid = 'u1'; timestamp = '2026-12-09T10:00:00Z'; cwd = $proj; sessionId = $hid; version = '2.1.0'; message = @{ role = 'user'; content = 'WINHIST claude history needle' } } | ConvertTo-Json -Compress -Depth 6
$a = @{ type = 'assistant'; uuid = 'a1'; timestamp = '2026-12-09T10:00:05Z'; cwd = $proj; sessionId = $hid; version = '2.1.0'; message = @{ id = 'msg_a1'; model = 'm'; role = 'assistant'; content = @(@{ type = 'text'; text = 'history reply' }); usage = @{ input_tokens = 10; output_tokens = 5 } } } | ConvertTo-Json -Compress -Depth 8
Set-Content $hist -Value $u, $a
$r = & $cli history import --json | ConvertFrom-Json
$r | ConvertTo-Json -Depth 8 | Out-File (Join-Path $out 'history.json')
$raw = & $cli sessions search --query WINHIST --json | Out-String
Write-Host $raw.Substring(0, [Math]::Min(1500, $raw.Length))
Check ($raw -match 'WINHIST' -and $raw -match 'claude_code') 'Claude history file under %USERPROFILE% imported and searchable'

Step 'other CLI commands'
foreach ($cmdArgs in @(@('doctor', '--json'), @('config', 'list', '--json'), @('backup', '--json'), @('plugin', 'list', '--json'), @('sync', '--json'))) {
  $o = & $cli @cmdArgs 2>&1 | Out-String
  Write-Host "cutokyo $($cmdArgs -join ' ') -> exit $LASTEXITCODE"
  $o | Out-File (Join-Path $out ("cli-" + $cmdArgs[0] + ".txt"))
}

Step 'desktop app'
$p = Start-Process $desktop -PassThru
Start-Sleep 20
$p.Refresh(); $h = $p.MainWindowHandle
Check ($h -ne [IntPtr]::Zero -and -not $p.HasExited) 'desktop window opened'
[W]::ShowWindow($h, 3) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 3
Shot 'w1-onboarding'
Click 458 331; Click 388 331; Start-Sleep 4; Shot 'w2-after-skip'
Click 78 154; Start-Sleep 4; Shot 'w3-sessions'
Click 78 196; Start-Sleep 4; Shot 'w4-metrics'
Click 78 238; Start-Sleep 4; Shot 'w4b-agent-tools'
Click 78 280; Start-Sleep 4; Shot 'w5-health'
Click 78 322; Start-Sleep 4; Shot 'w6-data'
Click 78 364; Start-Sleep 4; Shot 'w7-settings'
Click 78 154; Start-Sleep 3; Click 600 160; Start-Sleep 4; Shot 'w8-session-detail'
Stop-Process -Id $p.Id -Force

Step 'CLI uninstall removes everything'
$r = & $cli uninstall --json | ConvertFrom-Json
$r | ConvertTo-Json -Depth 6 | Write-Host
$left = @()
foreach ($f in "$HOME\.claude\settings.json", "$HOME\.codex\hooks.json") { if ((Test-Path $f) -and ((Get-Content $f -Raw) -match 'cutokyo')) { $left += $f } }
if (Test-Path "$HOME\.claude.json") { if ((Get-Content "$HOME\.claude.json" -Raw | ConvertFrom-Json).mcpServers.'cutokyo-search') { $left += 'claude mcp' } }
if (Get-ChildItem "$HOME\.config\opencode" -Recurse -Filter cutokyo.ts -ErrorAction SilentlyContinue) { $left += 'opencode plugin' }
Check ($left.Count -eq 0) "uninstall left nothing behind ($($left -join ', '))"

Step 'NSIS uninstall'
$un = Get-ChildItem (Split-Path $desktop) -Filter 'uninstall*.exe' | Select-Object -First 1
$dataDir = (& $cli config list --json | ConvertFrom-Json).data | ConvertTo-Json -Depth 6
Write-Host "config: $dataDir"
$db = Get-ChildItem "$env:LOCALAPPDATA\cutokyo" -Recurse -Filter cutokyo.db -ErrorAction SilentlyContinue | Select-Object -First 1
Write-Host "database: $($db.FullName)"
if ($un) { Start-Process $un.FullName -ArgumentList '/S' -Wait; Start-Sleep 5; Check (-not (Test-Path $desktop)) 'NSIS uninstaller removed the app'
  if ($db) { Check (Test-Path $db.FullName) 'NSIS uninstall kept the history database' } }

Write-Host "`nFAILED: $($failed.Count)"; $failed | ForEach-Object { Write-Host " - $_" }
if ($failed.Count -gt 0) { exit 1 }
