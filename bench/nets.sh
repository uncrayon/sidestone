set -e
mkdir -p nets; cd nets
K=https://media.katagotraining.org/uploaded/networks
for u in models_extra/lionffen_b6c64_3x3_v10.txt.gz models/kata1/kata1-b6c96-s175395328-d26788732.txt.gz models_extra/lionffen_b24c64_3x3_v3_12300.bin.gz models/kata1/kata1-b10c128-s1141046784-d204142634.txt.gz models/kata1/kata1-b15c192-s1672170752-d466197061.txt.gz models/kata1/kata1-b18c384nbt-s9996604416-d4316597426.bin.gz; do curl -fsSLO $K/$u; done
curl -fsSLO https://github.com/lightvector/KataGo/releases/download/v1.17.1/b10c384h6nbttflrs.bin.gz
