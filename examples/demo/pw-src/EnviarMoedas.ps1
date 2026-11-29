# Fixture sintética. Não executa operações do Perfect World.
param([string]$RecipientId)

if ([string]::IsNullOrWhiteSpace($RecipientId)) {
    throw 'PW-MOEDA-042: destinatário ausente'
}

"SIMULAÇÃO: destinatário $RecipientId aceito"
