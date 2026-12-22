output "cluster_name" {
  description = "EKS cluster name."
  value       = module.eks.cluster_name
}

output "cluster_region" {
  description = "AWS region containing the EKS cluster."
  value       = var.aws_region
}

output "backup_bucket_name" {
  description = "S3 bucket used for encrypted, versioned contract snapshots."
  value       = aws_s3_bucket.backups.id
}

output "backup_role_arn" {
  description = "IAM role ARN to annotate on the safe-haven-backup Kubernetes service account."
  value       = aws_iam_role.backup.arn
}
