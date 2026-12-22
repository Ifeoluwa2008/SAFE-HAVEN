# AWS EKS infrastructure

This Terraform root module provisions the AWS resources needed by the Kubernetes
API deployment: a three-AZ VPC, private EKS worker subnets, an EKS cluster with
encrypted Kubernetes Secrets, a versioned/private S3 backup bucket, and a
least-privilege IAM role for the backup CronJob using EKS IRSA. It does not
deploy application manifests or create Stellar identities.

## Prerequisites

- Terraform 1.6 or newer, AWS CLI, and `kubectl`.
- AWS credentials with permission to manage VPC, EKS, KMS, IAM, and S3 resources.
- A unique S3 bucket name and the trusted CIDR(s) used by cluster operators.
- Three available Availability Zones in the selected region.

The EKS public API endpoint is enabled but restricted to the explicitly supplied
`control_plane_allowed_cidrs`; the managed node group is in private subnets.
One NAT gateway is used to limit starter-environment cost; it is an egress
availability dependency, so production environments should consider one NAT
gateway per Availability Zone. NAT gateway and EKS charges apply. Review the
plan and AWS cost estimates before creating resources.

## Plan and apply

Choose a currently supported EKS Kubernetes version for the selected AWS region.
Copy the example variables file and replace every example value. Do not use the
documentation-only `203.0.113.10/32` address as an operator allowlist.

```bash
cd deploy/terraform
cp terraform.tfvars.example terraform.tfvars
# Edit terraform.tfvars with the real cluster version, trusted CIDR, and bucket name.
terraform init
terraform fmt -check -recursive
terraform validate
terraform plan -out=tfplan
terraform apply tfplan
```

Terraform state contains infrastructure metadata and must be stored remotely with
encryption, access control, and locking before a team uses this configuration.
The first bootstrap run uses local state; secure and migrate that state before
sharing or running Terraform from CI. Never commit `terraform.tfvars`, state
files, plan files, or AWS credentials.

After creation, configure `kubectl` using the cluster name and region from
Terraform outputs:

```bash
aws eks update-kubeconfig \
  --name "$(terraform output -raw cluster_name)" \
  --region "$(terraform output -raw cluster_region)"
```

Configure the backup settings in `deploy/kubernetes/backup.yaml`, set its
`safe-haven-backup` ServiceAccount annotation to
`terraform output -raw backup_role_arn`, and set the bucket name and region in
the ConfigMap. The role trusts only that service account and can write only
under the configured backup prefix. No long-lived AWS access key is needed.
Then follow the Kubernetes [deployment guide](../kubernetes/README.md).

The bucket lifecycle policy expires daily snapshots after 30 days, weekly after
84 days, and monthly after 365 days, including noncurrent object versions.
Do not separately apply `deploy/kubernetes/s3-lifecycle.json` to this bucket;
Terraform is the lifecycle-policy owner.

## Destroy

Backups and the EKS cluster contain operational state. Confirm backup retention
and export any required evidence before destroying resources. S3 bucket deletion
may be blocked while versions remain.

```bash
terraform plan -destroy
terraform destroy
```
