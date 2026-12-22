variable "aws_region" {
  description = "AWS region in which the VPC, EKS cluster, and backup bucket are created."
  type        = string
  default     = "us-east-1"
}

variable "cluster_name" {
  description = "Name of the EKS cluster."
  type        = string
  default     = "safe-haven"
}

variable "environment" {
  description = "Environment label applied to managed resources."
  type        = string
  default     = "staging"
}

variable "kubernetes_version" {
  description = "Supported EKS Kubernetes version, selected and maintained by the operator."
  type        = string
}

variable "control_plane_allowed_cidrs" {
  description = "CIDR ranges allowed to reach the public EKS Kubernetes API endpoint."
  type        = list(string)

  validation {
    condition = length(var.control_plane_allowed_cidrs) > 0 && alltrue([
      for cidr in var.control_plane_allowed_cidrs : can(cidrnetmask(cidr)) && cidr != "0.0.0.0/0"
    ])
    error_message = "Set trusted IPv4 CIDRs; do not expose the EKS API to 0.0.0.0/0."
  }
}

variable "vpc_cidr" {
  description = "IPv4 CIDR for the EKS VPC. Keep it non-overlapping with connected networks."
  type        = string
  default     = "10.20.0.0/16"

  validation {
    condition     = can(cidrsubnets(var.vpc_cidr, 4, 4, 4, 4, 4, 4))
    error_message = "The VPC CIDR must fit six non-overlapping /20 subnets."
  }
}

variable "node_instance_types" {
  description = "EC2 instance types used by the EKS managed node group."
  type        = list(string)
  default     = ["t3.medium"]
}

variable "node_min_size" {
  description = "Minimum number of EKS worker nodes."
  type        = number
  default     = 2

  validation {
    condition     = var.node_min_size >= 1 && var.node_desired_size >= var.node_min_size && var.node_desired_size <= var.node_max_size
    error_message = "Node sizes must satisfy 1 <= minimum <= desired <= maximum."
  }
}

variable "node_max_size" {
  description = "Maximum number of EKS worker nodes."
  type        = number
  default     = 4
}

variable "node_desired_size" {
  description = "Initial desired number of EKS worker nodes."
  type        = number
  default     = 2
}

variable "backup_bucket_name" {
  description = "Globally unique S3 bucket name for logical contract-state snapshots."
  type        = string
}

variable "backup_prefix" {
  description = "Prefix used for daily, weekly, and monthly backup objects."
  type        = string
  default     = "safe-haven/contracts"
}
