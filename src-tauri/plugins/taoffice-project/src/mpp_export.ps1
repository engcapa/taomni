$ErrorActionPreference = 'Stop'
$project = $null
try {
    if (Get-Process -Name WINPROJ -ErrorAction SilentlyContinue) {
        throw 'Close Microsoft Project before exporting an MPP.'
    }
    try {
        $project = New-Object -ComObject MSProject.Application
    } catch {
        throw 'MPP export requires an activated installation of Microsoft Project desktop.'
    }
    $project.DisplayAlerts = $false
    $missing = [Type]::Missing
    if (-not $project.FileOpenEx($env:TAOMNI_PROJECT_XML, $true, 0, $missing, $missing, $missing, $true)) {
        throw 'Microsoft Project could not open the project schedule.'
    }
    if (-not $project.FileSaveAs($env:TAOMNI_PROJECT_MPP)) {
        throw 'Microsoft Project could not save an MPP file.'
    }
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
} finally {
    if ($project -ne $null) {
        try { $project.Quit(0) } catch {}
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($project)
    }
}
