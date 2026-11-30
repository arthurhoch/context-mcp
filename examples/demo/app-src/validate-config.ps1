# Valida o parâmetro do exemplo.
param([string]$ConfigPath)

if ([string]::IsNullOrWhiteSpace($ConfigPath)) {
    throw 'CONFIG-001: caminho de configuração ausente'
}

"Caminho aceito: $ConfigPath"
