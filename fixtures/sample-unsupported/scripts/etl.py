"""Small ETL helper used to test the "unsupported language" path."""
import csv


def main() -> None:
    with open("data.csv", newline="", encoding="utf-8") as handle:
        for row in csv.reader(handle):
            print(row)


if __name__ == "__main__":
    main()
