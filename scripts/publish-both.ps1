# 一键把当前改动推到 Gitee 和 GitHub。
# GitHub 在国内网络下经常 TLS 握手失败，这个脚本会带退避一直重试；
# 如果你开了代理，把 -Proxy 指向代理端口（例如 http://127.0.0.1:7890）。
param(
    [string]$Proxy = "",
    [int]$Retries = 20,
    [int]$DelaySeconds = 60
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Invoke-Remote([string]$remote) {
    $args = @("push", $remote, "main")
    if ($Proxy) { $args = @("-c", "http.proxy=$Proxy") + $args }
    for ($i = 1; $i -le $Retries; $i++) {
        & git @args 2>&1 | Out-Host
        if ($LASTEXITCODE -eq 0) {
            Write-Host "[$remote] 推送成功（第 $i 次）" -ForegroundColor Green
            return $true
        }
        Write-Host "[$remote] 第 $i 次失败，${DelaySeconds}s 后重试" -ForegroundColor Yellow
        Start-Sleep -Seconds $DelaySeconds
    }
    Write-Host "[$remote] 重试用尽，仍未成功" -ForegroundColor Red
    return $false
}

# Gitee 先推：国内线路通常一次就过
Invoke-Remote "gitee" | Out-Null
Invoke-Remote "origin" | Out-Null