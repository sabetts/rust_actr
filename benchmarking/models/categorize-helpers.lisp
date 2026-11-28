; Task helpers for the unit 8 categorization model.

(defparameter *cat1* '((small large medium small)
                       (medium small large medium)
                       (small medium medium medium)
                       (small medium large medium)
                       (small medium large large)))

(defparameter *cat2* '((large small small small)
                       (medium medium small large)
                       (large small large small)
                       (large small large large)
                       (large small small large)))

(defparameter *slots* '(eh es nl mh))
(defparameter *attribute-offset* 0)
(defparameter *max-norm* 1.030062)

(defun size-anchor (size)
  (if (string-equal size "small")
      -.9
      (if (string-equal size "medium")
          0
          (if (string-equal size "large")
              .9
              nil))))

(defun normal-density (x m)
  (* *max-norm* (exp (- (/ (* (- x m) (- x m)) .3)))))

(defun scale-sim (x max)
  (- (/ x max) 1.0))

(defun size-similarities (a b)
  (if (numberp b)
      (let ((anchor (size-anchor a)))
        (if anchor
            (scale-sim (normal-density (- b *attribute-offset*) anchor) *max-norm*)
            nil))
      nil))

(defun create-example-memories ()
  (dolist (slot *slots*)
    (extend-possible-slots slot nil)
    (define-chunks-fct `((,slot isa chunk))))
  (dolist (example *cat1*)
    (add-dm-fct `((isa example category 1 ,@(mapcan 'list *slots* example)))))
  (dolist (example *cat2*)
    (add-dm-fct `((isa example category 2 ,@(mapcan 'list *slots* example))))))

(add-act-r-command "size-similarities" 'size-similarities
                   "Categorize model's similarity hook function.")
(add-act-r-command "create-example-memories" 'create-example-memories
                   "Categorize task function to add the initial example chunks.")
