$ErrorActionPreference = 'Stop'
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (!(Test-Path -LiteralPath $compiler)) {
    throw 'The 64-bit .NET Framework 4.8 compiler was not found.'
}

Push-Location -LiteralPath $PSScriptRoot
try {
    $compilerArguments = @(
        '/nologo', '/target:winexe', '/optimize+', '/codepage:65001'
        '/out:GU Mod管理器.exe'
        '/r:System.IO.Compression.dll', '/r:System.IO.Compression.FileSystem.dll', '/r:System.Web.Extensions.dll'
        '/resource:catalog.tsv,catalog', '/resource:names.tsv,names', '/resource:packages.tsv,packages'
        'Manager.cs', 'Switch.cs', 'History.cs', 'Install.cs', 'Input.cs', 'Ids.cs', 'QuestCategories.cs'
    )
    & $compiler @compilerArguments
    if ($LASTEXITCODE -ne 0) {
        throw "Compilation failed with exit code $LASTEXITCODE."
    }
} finally {
    Pop-Location
}
