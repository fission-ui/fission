use fission_core::{
    BiometricAuthenticateRequest, BiometricAuthenticateResult, BiometricAvailability,
    BiometricError, BiometricKind,
};
pub(crate) use fission_shell::providers::register_biometric_capabilities;
pub use fission_shell::providers::BiometricHost;

/// Default provider used when the active shell has no biometric integration.
#[derive(Debug, Default)]
pub struct UnsupportedBiometricHost;

impl BiometricHost for UnsupportedBiometricHost {
    fn availability(&self) -> Result<BiometricAvailability, BiometricError> {
        Ok(BiometricAvailability {
            reason: Some("biometric authentication is not supported by this host".into()),
            ..Default::default()
        })
    }

    fn authenticate(
        &self,
        _request: BiometricAuthenticateRequest,
    ) -> Result<BiometricAuthenticateResult, BiometricError> {
        Err(BiometricError::unsupported("authenticate"))
    }

    fn cancel_authentication(&self) -> Result<(), BiometricError> {
        Err(BiometricError::unsupported("cancel_authentication"))
    }
}

/// In-process biometric host for tests and non-OS environments.
#[derive(Debug, Clone)]
pub struct MemoryBiometricHost {
    availability: BiometricAvailability,
    result: BiometricAuthenticateResult,
}

impl MemoryBiometricHost {
    pub fn new(availability: BiometricAvailability, result: BiometricAuthenticateResult) -> Self {
        Self {
            availability,
            result,
        }
    }
}

impl Default for MemoryBiometricHost {
    fn default() -> Self {
        Self {
            availability: BiometricAvailability {
                supported: true,
                enrolled: true,
                strong: true,
                weak: true,
                device_credential: true,
                kinds: vec![BiometricKind::Face, BiometricKind::Fingerprint],
                reason: None,
            },
            result: BiometricAuthenticateResult {
                verified: true,
                kind: Some(BiometricKind::Face),
                used_device_credential: false,
            },
        }
    }
}

impl BiometricHost for MemoryBiometricHost {
    fn availability(&self) -> Result<BiometricAvailability, BiometricError> {
        Ok(self.availability.clone())
    }

    fn authenticate(
        &self,
        _request: BiometricAuthenticateRequest,
    ) -> Result<BiometricAuthenticateResult, BiometricError> {
        Ok(self.result.clone())
    }

    fn cancel_authentication(&self) -> Result<(), BiometricError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_host_reports_unavailable() {
        let host = UnsupportedBiometricHost;
        let availability = host.availability().unwrap();

        assert!(!availability.supported);
        assert!(host
            .authenticate(BiometricAuthenticateRequest::default())
            .is_err());
    }

    #[test]
    fn memory_host_authenticates() {
        let host = MemoryBiometricHost::default();
        let availability = host.availability().unwrap();
        assert!(availability.supported);

        let result = host
            .authenticate(BiometricAuthenticateRequest {
                reason: "Unlock".into(),
                ..Default::default()
            })
            .unwrap();
        assert!(result.verified);
    }
}
