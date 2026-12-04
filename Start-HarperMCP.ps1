<#
.SYNOPSIS
    Starts standalone Harper MCP Docker container in Streamable HTTP mode on Port 54090.
    Mounts C:\Projects as /workspace for lint_file and .harper-dictionary.txt discovery.
#>
[CmdletBinding()]
param(
    [string]$ContainerName = "harper-mcp",
    [int]$Port = 54090,
    [string]$WorkspaceDir = "C:\Projects",
    [string]$Image = "harper-mcp:latest"
)

$ErrorActionPreference = "Continue"

$tcpClient = New-Object System.Net.Sockets.TcpClient
$iar = $tcpClient.BeginConnect("127.0.0.1", $Port, $null, $null)
$isOnline = $iar.AsyncWaitHandle.WaitOne(300, $false)
$tcpClient.Close()

if ($isOnline) {
    Write-Host "[OK] Harper MCP is already online at http://127.0.0.1:$Port/mcp" -ForegroundColor Green
    return
}

docker info 2>&1 | Out-Null
if ($LASTEXITCODE -ne 0) {
    & "C:\AI\Ensure-Docker.ps1"
    if ($LASTEXITCODE -ne 0) {
        Write-Host "[Error] Docker daemon did not become ready. Harper MCP on port $Port not started." -ForegroundColor Red
        exit 1
    }
}

$existing = docker ps -a --filter "name=^/${ContainerName}$" --format "{{.Names}}"
if ($existing -eq $ContainerName) {
    Write-Host "[*] Starting existing Harper MCP container '$ContainerName'..." -ForegroundColor Yellow
    docker start $ContainerName | Out-Null
} else {
    $imageExists = docker images -q $Image
    if (-not $imageExists) {
        Write-Host "[*] Image '$Image' not found locally. Building from $PSScriptRoot..." -ForegroundColor Yellow
        docker build -t $Image $PSScriptRoot
        if ($LASTEXITCODE -ne 0) {
            Write-Host "[Error] Failed to build Docker image '$Image'." -ForegroundColor Red
            exit 1
        }
    }

    Write-Host "[*] Creating and starting Harper MCP container '$ContainerName' on port $Port..." -ForegroundColor Yellow
    docker run -d --name $ContainerName -p "127.0.0.1:${Port}:8080" -v "${WorkspaceDir}:/workspace" $Image --http 0.0.0.0:8080 | Out-Null
}

Write-Host "[OK] Harper MCP started -> http://127.0.0.1:$Port/mcp (Health: http://127.0.0.1:$Port/health)" -ForegroundColor Green
