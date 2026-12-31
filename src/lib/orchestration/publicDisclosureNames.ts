// This expression is shared by ZIP inventories and the independently
// approved directory-name list. Do not use it to infer that a name is public.
export const sensitive = /credential|accesskey|private|token|secret|bearer|pass(?:word|code|phrase|wd)|auth|cookie|vault|api[_-]?key|ssh|otp|session|wallet|recovery|kubeconfig|netrc|shadow|id_(?:rsa|ecdsa|ed25519)|[0-9]{8}/i;
