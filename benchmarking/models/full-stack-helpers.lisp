; Similarity hook for the full-stack battery's procedural partial matching.

(defun full-stack-number-sims (a b)
  (when (and (numberp a) (numberp b))
    (- (/ (abs (- a b)) 100.0))))
