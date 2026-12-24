set -euo pipefail
project=globalart-hail-6454828151
account=hail-publisher@$project.iam.gserviceaccount.com
if ! gcloud projects describe "$project" >/dev/null 2>&1; then
  gcloud projects create "$project" --name="Hail Softphone"
fi
number=$(gcloud projects describe "$project" --format='value(projectNumber)')
gcloud services enable androidpublisher.googleapis.com iam.googleapis.com iamcredentials.googleapis.com sts.googleapis.com --project="$project"
if ! gcloud iam service-accounts describe "$account" --project="$project" >/dev/null 2>&1; then
  gcloud iam service-accounts create hail-publisher --display-name="Hail Softphone" --project="$project"
fi
pool=(--location=global --project="$project")
state=$(gcloud iam workload-identity-pools describe hail-github "${pool[@]}" --format='value(state)' 2>/dev/null || true)
if [ -z "$state" ]; then
  gcloud iam workload-identity-pools create hail-github "${pool[@]}" --display-name="Hail Softphone"
elif [ "$state" = DELETED ]; then
  gcloud iam workload-identity-pools undelete hail-github "${pool[@]}"
fi
provider=(--workload-identity-pool=hail-github "${pool[@]}")
oidc=(
  --issuer-uri=https://token.actions.githubusercontent.com
  --attribute-mapping="google.subject=assertion.sub,attribute.repository_id=assertion.repository_id"
  --attribute-condition="assertion.repository_owner_id=='79383148' && assertion.repository_id=='1480683593' && assertion.ref=='refs/heads/main' && assertion.environment=='google-play' && assertion.workflow_ref=='GlobalArtInc/hail/.github/workflows/google-play.yml@refs/heads/main' && (assertion.event_name=='push' || assertion.event_name=='workflow_dispatch')"
)
state=$(gcloud iam workload-identity-pools providers describe actions "${provider[@]}" --format='value(state)' 2>/dev/null || true)
if [ -z "$state" ]; then
  gcloud iam workload-identity-pools providers create-oidc actions "${provider[@]}" "${oidc[@]}"
else
  if [ "$state" = DELETED ]; then
    gcloud iam workload-identity-pools providers undelete actions "${provider[@]}"
  fi
  gcloud iam workload-identity-pools providers update-oidc actions "${provider[@]}" "${oidc[@]}"
fi
gcloud iam service-accounts add-iam-policy-binding "$account" --project="$project" \
  --role=roles/iam.workloadIdentityUser \
  --member="principalSet://iam.googleapis.com/projects/$number/locations/global/workloadIdentityPools/hail-github/attribute.repository_id/1480683593"
echo "Project number: $number"
echo "Play Console user: $account"
