<#
.SYNOPSIS
    Stops the standalone Harper MCP Docker container.
#>
[CmdletBinding()]
param(
    [string]$ContainerName = "harper-mcp",
    [switch]$Remove
)

$ErrorActionPreference = "Continue"

docker info 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) {
    Write-Host "[Warning] Docker daemon is not running; nothing to stop." -ForegroundColor Yellow
    return
}

$running = docker ps --filter "name=^/${ContainerName}$" --format "{{.Names}}"
if ($running -eq $ContainerName) {
    docker stop $ContainerName | Out-Null
    Write-Host "[OK] Harper MCP container '$ContainerName' stopped." -ForegroundColor Green
} else {
    Write-Host "[OK] Harper MCP container '$ContainerName' is not running." -ForegroundColor Green
}

if ($Remove) {
    docker rm $ContainerName 2>&1 | Out-Null
    Write-Host "[OK] Container '$ContainerName' removed." -ForegroundColor Green
}
