Import-Module 'D:\build_tmp\psm\AudioDeviceCmdlets\AudioDeviceCmdlets.dll' -Force
$play = Get-AudioDevice -Playback
$rec  = Get-AudioDevice -Recording
Write-Output ("默认播放 = [" + $play.Index + "] " + $play.Name)
Write-Output ("默认录音 = [" + $rec.Index + "] " + $rec.Name)
Write-Output "--- 全部录音端点 ---"
Get-AudioDevice -List | Where-Object { $_.Type -eq 'Recording' } | Select-Object Index,Name,Default | Format-Table -AutoSize | Out-String -Width 200
