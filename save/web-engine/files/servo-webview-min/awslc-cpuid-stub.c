/* redox-rpi #1229 feasibility: aws-lc has no aarch64 CPU detection for Redox.
 * Without it OPENSSL_armcap_P stays 0 and aws-lc uses its generic code. */
void aws_lc_0_45_0_OPENSSL_cpuid_setup(void) {}
